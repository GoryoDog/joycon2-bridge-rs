//! Windows 11 x64. The only mutating OS call is DiInstallDevice on the same
//! devnode we inspected. No generated INFs, broad hardware-ID updates, filters,
//! certificate operations, device removal or registry edits.

use std::{
    io,
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Devices::{DeviceAndDriverInstallation::*, Properties::*},
    Foundation::{DEVPROPKEY, ERROR_NO_MORE_ITEMS, GetLastError},
    System::SystemInformation::GetSystemWindowsDirectoryW,
};

use super::{Backend, Driver, Oem, State, bluetooth};
use sha2::{Digest, Sha256};

pub(super) struct SetupApi;

fn check(ok: i32, action: &str) -> Result<(), String> {
    if ok == 0 {
        Err(format!("{action}: {}", io::Error::last_os_error()))
    } else {
        Ok(())
    }
}

fn string(data: &[u16]) -> Result<String, String> {
    let len = data
        .iter()
        .position(|&x| x == 0)
        .ok_or("Missing string terminator")?;
    String::from_utf16(&data[..len]).map_err(|_| "Invalid SetupAPI string".into())
}

fn inf_path(name: &str) -> Result<String, String> {
    // Do not trust %SystemRoot% or any path from the command line.
    let mut path = [0; 260];
    let count = unsafe { GetSystemWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) };
    if count == 0 || count as usize >= path.len() {
        return Err("Cannot locate the Windows INF directory.".into());
    }
    Ok(format!(r"{}\INF\{}", string(&path)?, name))
}

fn digest(name: &str) -> Result<[u8; 32], String> {
    let data =
        std::fs::read(inf_path(name)?).map_err(|err| format!("Read installed {name}: {err}"))?;
    Ok(Sha256::digest(data).into())
}

fn system_inf(driver: Driver) -> Result<String, String> {
    if let Some(expected) = driver.digest
        && digest(driver.inf)? != *expected
    {
        return Err(format!(
            "The original Bluetooth package {} has changed. Check Device Manager.",
            driver.inf
        ));
    }
    inf_path(driver.inf)
}

struct Set(HDEVINFO);

impl Drop for Set {
    fn drop(&mut self) {
        // The set also owns the driver lists and their reserved pointers.
        unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

impl Set {
    fn new() -> Result<Self, String> {
        let set = unsafe { SetupDiCreateDeviceInfoList(null(), null_mut()) };
        if set == -1 {
            return Err(format!(
                "Create SetupAPI set: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(Self(set))
    }

    fn open(&self, id: &str, flags: u32) -> Result<SP_DEVINFO_DATA, String> {
        let mut device = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        let wide: Vec<_> = id.encode_utf16().chain([0]).collect();
        check(
            unsafe {
                SetupDiOpenDeviceInfoW(self.0, wide.as_ptr(), null_mut(), flags, &mut device)
            },
            "Open selected UB500",
        )?;
        let mut live = 0;
        if unsafe { CM_Locate_DevNodeW(&mut live, wide.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) }
            != CR_SUCCESS
            || live != device.DevInst
        {
            return Err("The selected UB500 is no longer present.".into());
        }
        Ok(device)
    }

    fn property(
        &self,
        device: &SP_DEVINFO_DATA,
        key: &DEVPROPKEY,
        expected: DEVPROPTYPE,
    ) -> Result<String, String> {
        let mut buf = [0u16; 2048];
        let mut size = 0;
        let mut kind = 0;
        check(
            unsafe {
                SetupDiGetDevicePropertyW(
                    self.0,
                    device,
                    key,
                    &mut kind,
                    buf.as_mut_ptr().cast(),
                    size_of_val(&buf) as u32,
                    &mut size,
                    0,
                )
            },
            "Read UB500 property",
        )?;
        if kind != expected
            || size < 2
            || !size.is_multiple_of(2)
            || size as usize > size_of_val(&buf)
        {
            return Err("Unexpected device property type or size.".into());
        }
        let values = &buf[..size as usize / 2];
        if !values.ends_with(&[0]) {
            return Err("Unterminated device property.".into());
        }
        String::from_utf16(&values[..values.len() - 1])
            .map_err(|_| "Invalid device property.".into())
    }

    fn id(&self, device: &SP_DEVINFO_DATA) -> Result<String, String> {
        let mut id = [0; 200];
        check(
            unsafe {
                SetupDiGetDeviceInstanceIdW(
                    self.0,
                    device,
                    id.as_mut_ptr(),
                    id.len() as u32,
                    null_mut(),
                )
            },
            "Read USB instance ID",
        )?;
        string(&id)
    }

    fn status(&self, device: &SP_DEVINFO_DATA) -> Result<(bool, Option<u32>), String> {
        let (mut status, mut problem) = (0, 0);
        if unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, device.DevInst, 0) }
            != CR_SUCCESS
        {
            return Err("Cannot read the status of the selected UB500.".into());
        }
        let warning = (status & DN_HAS_PROBLEM != 0).then_some(problem);
        Ok((status & DN_STARTED != 0 && warning.is_none(), warning))
    }

    fn state(&self, device: &SP_DEVINFO_DATA) -> Result<State, String> {
        let instance = self.id(device)?;
        let (started, warning) = self.status(device)?;
        if let Some(problem) = warning {
            match problem {
                CM_PROB_NEED_RESTART => {
                    return Err("Restart Windows before changing this UB500.".into());
                }
                CM_PROB_DISABLED | CM_PROB_DISABLED_SERVICE => {
                    return Err("The selected UB500 is disabled.".into());
                }
                _ => {} // A second inbox Bluetooth radio may not have started.
            }
        }
        let service = self.property(device, &DEVPKEY_Device_Service, DEVPROP_TYPE_STRING)?;
        let inf = self.property(device, &DEVPKEY_Device_DriverInfPath, DEVPROP_TYPE_STRING)?;
        let oem = if service.eq_ignore_ascii_case("BTHUSB") && !inf.eq_ignore_ascii_case("bth.inf")
        {
            let mut oem = Oem {
                inf: inf.to_ascii_lowercase(),
                model: self
                    .property(
                        device,
                        &DEVPKEY_Device_MatchingDeviceId,
                        DEVPROP_TYPE_STRING,
                    )?
                    .to_ascii_uppercase(),
                digest: [0; 32],
            };
            oem.validate()?;
            oem.digest = digest(&oem.inf)?;
            Some(oem)
        } else {
            None
        };
        Ok(State {
            instance,
            hardware_ids: self.property(
                device,
                &DEVPKEY_Device_HardwareIds,
                DEVPROP_TYPE_STRING_LIST,
            )?,
            compatible_ids: self.property(
                device,
                &DEVPKEY_Device_CompatibleIds,
                DEVPROP_TYPE_STRING_LIST,
            )?,
            service,
            inf,
            oem,
            started,
        })
    }

    fn build(&self, target: Driver) -> Result<(), String> {
        // A device-specific class list would be restricted to the current
        // class (Bluetooth or USBDevice). Build one classless in-memory list
        // containing only this verified INF, then inherit it into one devnode.
        let mut p = SP_DEVINSTALL_PARAMS_W {
            cbSize: size_of::<SP_DEVINSTALL_PARAMS_W>() as u32,
            ..Default::default()
        };
        check(
            unsafe { SetupDiGetDeviceInstallParamsW(self.0, null(), &mut p) },
            "Get driver search parameters",
        )?;
        let path: Vec<_> = system_inf(target)?.encode_utf16().chain([0]).collect();
        if path.len() > p.DriverPath.len() {
            return Err("System INF path is too long.".into());
        }
        p.DriverPath[..path.len()].copy_from_slice(&path);
        p.Flags |= DI_ENUMSINGLEINF;
        p.FlagsEx |= DI_FLAGSEX_ALLOWEXCLUDEDDRVS | DI_FLAGSEX_NO_CLASSLIST_NODE_MERGE;
        check(
            unsafe { SetupDiSetDeviceInstallParamsW(self.0, null(), &p) },
            "Limit driver search to one INF",
        )?;
        let action = format!("Read Windows {}", target.inf);
        check(
            unsafe { SetupDiBuildDriverInfoList(self.0, null_mut(), SPDIT_CLASSDRIVER) },
            &action,
        )
    }

    fn model(
        &self,
        device: Option<&SP_DEVINFO_DATA>,
        target: Driver,
    ) -> Result<SP_DRVINFO_DATA_V2_W, String> {
        let device = device.map_or(null(), std::ptr::from_ref);
        let expected = system_inf(target)?;
        let mut selected = None;
        for index in 0.. {
            let mut driver = SP_DRVINFO_DATA_V2_W {
                cbSize: size_of::<SP_DRVINFO_DATA_V2_W>() as u32,
                ..Default::default()
            };
            if unsafe {
                SetupDiEnumDriverInfoW(self.0, device, SPDIT_CLASSDRIVER, index, &mut driver)
            } == 0
            {
                if unsafe { GetLastError() } == ERROR_NO_MORE_ITEMS {
                    break;
                }
                return Err(format!(
                    "Enumerate {}: {}",
                    target.inf,
                    io::Error::last_os_error()
                ));
            }
            // HardwareID is a variable-length UTF-16 array at the end of the
            // detail record. Back it with an aligned, initialized buffer.
            let mut buf = [0u64; 1024];
            let details = buf.as_mut_ptr().cast::<SP_DRVINFO_DETAIL_DATA_W>();
            unsafe {
                (*details).cbSize = size_of::<SP_DRVINFO_DETAIL_DATA_W>() as u32;
            }
            check(
                unsafe {
                    SetupDiGetDriverInfoDetailW(
                        self.0,
                        device,
                        &driver,
                        details,
                        size_of_val(&buf) as u32,
                        null_mut(),
                    )
                },
                "Read driver details",
            )?;
            let offset = std::mem::offset_of!(SP_DRVINFO_DETAIL_DATA_W, HardwareID);
            // SAFETY: the start is u16-aligned and the slice ends at the buffer's end.
            let tail = unsafe {
                std::slice::from_raw_parts(
                    buf.as_ptr().cast::<u8>().add(offset).cast::<u16>(),
                    (size_of_val(&buf) - offset) / 2,
                )
            };
            if !string(tail)?.eq_ignore_ascii_case(target.model) {
                continue;
            }
            let inf = unsafe { string(&(*details).InfFileName)? };
            let mut params = SP_DRVINSTALL_PARAMS {
                cbSize: size_of::<SP_DRVINSTALL_PARAMS>() as u32,
                ..Default::default()
            };
            check(
                unsafe { SetupDiGetDriverInstallParamsW(self.0, device, &driver, &mut params) },
                "Read driver trust flags",
            )?;
            let required = DNF_INF_IS_SIGNED
                | if target.digest.is_none() {
                    DNF_INBOX_DRIVER
                } else {
                    0
                };
            if !inf.eq_ignore_ascii_case(&expected)
                || params.Flags & (required | DNF_BAD_DRIVER) != required
                || selected.is_some()
            {
                return Err(format!(
                    "Ambiguous or untrusted driver {inf} (flags {:#x}).",
                    params.Flags
                ));
            }
            selected = Some(driver);
        }
        selected.ok_or_else(|| {
            format!(
                "Signed Windows {} model {} was not found.",
                target.inf, target.model
            )
        })
    }
}

// Read present USB devnodes across setup classes, without requiring a published
// device interface or a successful hub descriptor request. No install calls here.
pub(super) fn present_radios() -> Result<Vec<super::inventory::Radio>, String> {
    let raw = unsafe {
        SetupDiGetClassDevsW(
            null(),
            windows_sys::core::w!("USB"),
            null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        )
    };
    if raw == -1 {
        return Err(format!(
            "List present USB devices: {}",
            io::Error::last_os_error()
        ));
    }
    let set = Set(raw);
    let mut radios = Vec::new();
    for index in 0.. {
        let mut device = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut device) } == 0 {
            if unsafe { GetLastError() } == ERROR_NO_MORE_ITEMS {
                break;
            }
            return Err(format!(
                "Read USB inventory: {}",
                io::Error::last_os_error()
            ));
        }
        let Ok(instance) = set.id(&device) else {
            continue;
        };
        let id = format!("usb:2357:0604:{}", instance.to_ascii_lowercase());
        if super::instance_id(&id).is_err() {
            continue;
        }
        let location = set
            .property(&device, &DEVPKEY_Device_LocationInfo, DEVPROP_TYPE_STRING)
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| instance.rsplit('\\').next().unwrap_or(&instance).to_owned());
        let (started, problem) = set.status(&device).unwrap_or_default();
        let service = set
            .property(&device, &DEVPKEY_Device_Service, DEVPROP_TYPE_STRING)
            .ok();
        let inf = set
            .property(&device, &DEVPKEY_Device_DriverInfPath, DEVPROP_TYPE_STRING)
            .ok();
        let verified = set.state(&device).and_then(|state| {
            let driver = if state.service.eq_ignore_ascii_case(super::WINUSB.service) {
                super::WINUSB
            } else {
                bluetooth(state.oem.as_ref())?
            };
            state.verify(&instance, driver)?;
            if Some(&state.service) != service.as_ref() || Some(&state.inf) != inf.as_ref() {
                return Err("Driver changed. Refresh adapters.".into());
            }
            Ok(())
        });
        radios.push(super::inventory::Radio {
            id,
            location,
            service,
            inf,
            started,
            problem,
            blocked: verified.err(),
        });
    }
    Ok(radios)
}

#[test]
fn read_only_inventory_excludes_children_and_non_ub500_devices() {
    for radio in present_radios().unwrap() {
        assert!(super::instance_id(&radio.id).is_ok());
    }
}

impl Backend for SetupApi {
    fn read(&self, id: &str) -> Result<State, String> {
        let set = Set::new()?;
        set.state(&set.open(id, 0)?)
    }

    fn install(&self, id: &str, from: Driver, to: Driver) -> Result<bool, String> {
        // Require the reverse model to exist before taking over a Bluetooth radio.
        if to.service == "WinUSB" {
            let reverse = Set::new()?;
            reverse.build(from)?;
            reverse.model(None, from)?;
        }
        let set = Set::new()?;
        set.build(to)?;
        let device = set.open(id, DIOD_INHERIT_CLASSDRVS)?;
        let model = set.model(Some(&device), to)?;
        let live = set.state(&device)?;
        live.verify(id, from)?;
        if to.digest.is_some()
            && !live
                .hardware_ids
                .split('\0')
                .any(|s| s.eq_ignore_ascii_case(to.model))
        {
            return Err(
                "The original Bluetooth driver does not match the current radio revision.".into(),
            );
        }
        let mut reboot = 0;
        check(
            unsafe { DiInstallDevice(null_mut(), set.0, &device, &model, 0, &mut reboot) },
            "Install the selected signed driver on this UB500. Check Device Manager before retrying",
        )?;
        Ok(reboot != 0)
    }

    fn pause(&self) {
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn reads_inbox_driver_models_without_installing() {
    for driver in [super::WINUSB, super::BLUETOOTH] {
        let path = system_inf(driver).unwrap();
        // Some Windows Server images omit Bluetooth. Absence must fail closed.
        let set = Set::new().unwrap();
        let model = set.build(driver).and_then(|()| set.model(None, driver));
        if std::path::Path::new(&path).is_file() {
            model.unwrap();
        } else {
            assert!(model.is_err());
        }
    }
}
