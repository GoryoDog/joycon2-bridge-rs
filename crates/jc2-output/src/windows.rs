//! Windows API boundary. No class-wide filter write, broad update-driver call,
//! all-port detach, certificate import, or vendor installer is present.
use crate::installer::*;
use crate::usbip::*;
use crate::{OutputError, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::Properties::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Cryptography::*;
use windows_sys::Win32::Security::WinTrust::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW};
use windows_sys::Win32::System::Threading::*;
use windows_sys::core::GUID;

const USB_CLASS: GUID = GUID::from_u128(0x36fc9e60_c465_11cf_8056_444553540000);
const VHCI_INTERFACE: GUID = GUID::from_u128(0xb4030c06_dc5f_4fcc_87eb_e5515a0935c0);
const OWNER_VALUE: &str = "JoyCon2BridgeOwner";

struct Handle(usize);
impl Handle {
    fn new(value: HANDLE) -> Result<Self> {
        if value.is_null() || value == INVALID_HANDLE_VALUE {
            Err(last_error())
        } else {
            Ok(Self(value as usize))
        }
    }
    fn raw(&self) -> HANDLE {
        self.0 as HANDLE
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.raw());
        }
    }
}

struct DeviceSet(HDEVINFO);
impl DeviceSet {
    fn new(raw: HDEVINFO) -> Result<Self> {
        if raw == INVALID_HANDLE_VALUE as isize {
            Err(last_error())
        } else {
            Ok(Self(raw))
        }
    }
    fn empty() -> Result<Self> {
        Self::new(unsafe { SetupDiCreateDeviceInfoList(&USB_CLASS, null_mut()) })
    }
}
impl Drop for DeviceSet {
    fn drop(&mut self) {
        unsafe {
            SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

struct ServiceHandle(SC_HANDLE);
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}

fn last_error() -> OutputError {
    OutputError::Io(std::io::Error::last_os_error())
}
fn bool_result(value: i32) -> Result<()> {
    if value == 0 {
        Err(last_error())
    } else {
        Ok(())
    }
}
fn cm_result(value: CONFIGRET) -> Result<()> {
    if value == CR_SUCCESS {
        Ok(())
    } else {
        Err(OutputError::Blocked(format!(
            "Configuration Manager returned 0x{value:08x}"
        )))
    }
}
fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain(Some(0)).collect()
}
fn string_from_wide(value: &[u16]) -> String {
    String::from_utf16_lossy(&value[..value.iter().position(|&x| x == 0).unwrap_or(value.len())])
}
fn strings_from_wide(value: &[u16]) -> Vec<String> {
    value
        .split(|&x| x == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}
fn new_devinfo() -> SP_DEVINFO_DATA {
    SP_DEVINFO_DATA {
        cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    }
}

fn device_id(devinst: u32) -> Result<String> {
    let mut buffer = [0u16; 1024];
    cm_result(unsafe { CM_Get_Device_IDW(devinst, buffer.as_mut_ptr(), buffer.len() as u32, 0) })?;
    Ok(string_from_wide(&buffer))
}

fn locate(id: &str) -> Result<u32> {
    let mut node = 0;
    cm_result(unsafe {
        CM_Locate_DevNodeW(&mut node, wide(id).as_ptr(), CM_LOCATE_DEVNODE_NORMAL)
    })?;
    Ok(node)
}

fn children(devinst: u32) -> Result<Vec<u32>> {
    let mut result = Vec::new();
    let mut child = 0;
    let status = unsafe { CM_Get_Child(&mut child, devinst, 0) };
    if status == CR_NO_SUCH_DEVNODE {
        return Ok(result);
    }
    cm_result(status)?;
    loop {
        result.push(child);
        let status = unsafe { CM_Get_Sibling(&mut child, child, 0) };
        if status == CR_NO_SUCH_DEVNODE {
            break;
        }
        cm_result(status)?;
    }
    Ok(result)
}

fn property(set: &DeviceSet, info: &SP_DEVINFO_DATA, key: u32) -> Result<Vec<u16>> {
    let mut data = vec![0u16; 8192];
    let mut required = 0;
    let ok = unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            set.0,
            info,
            key,
            null_mut(),
            data.as_mut_ptr().cast(),
            (data.len() * 2) as u32,
            &mut required,
        )
    };
    if ok == 0 {
        let error = unsafe { GetLastError() };
        if error == ERROR_INVALID_DATA || error == ERROR_NOT_FOUND {
            return Ok(Vec::new());
        }
        return Err(last_error());
    }
    data.truncate(required as usize / 2);
    Ok(data)
}

fn device_property(set: &DeviceSet, info: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Result<Vec<u16>> {
    let mut data = vec![0u16; 8192];
    let mut required = 0;
    let mut kind = 0;
    let ok = unsafe {
        SetupDiGetDevicePropertyW(
            set.0,
            info,
            key,
            &mut kind,
            data.as_mut_ptr().cast(),
            (data.len() * 2) as u32,
            &mut required,
            0,
        )
    };
    if ok == 0 {
        if unsafe { GetLastError() } == ERROR_NOT_FOUND {
            return Ok(Vec::new());
        }
        return Err(last_error());
    }
    data.truncate(required as usize / 2);
    Ok(data)
}

struct OwnerKey(HKEY);

impl Drop for OwnerKey {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn missing_owner_key(error: u32) -> Result<Option<String>> {
    match error {
        ERROR_FILE_NOT_FOUND | ERROR_KEY_DOES_NOT_EXIST => Ok(None),
        other => Err(OutputError::Blocked(format!(
            "Read USBIP controller ownership key (0x{other:08X}): {}",
            std::io::Error::from_raw_os_error(other as i32)
        ))),
    }
}

fn owner_value(set: &DeviceSet, info: &SP_DEVINFO_DATA) -> Result<Option<String>> {
    let key = unsafe {
        SetupDiOpenDevRegKey(set.0, info, DICS_FLAG_GLOBAL, 0, DIREG_DEV, KEY_QUERY_VALUE)
    };
    if key == INVALID_HANDLE_VALUE {
        return missing_owner_key(unsafe { GetLastError() });
    }
    read_owner(&OwnerKey(key))
}

fn read_owner(key: &OwnerKey) -> Result<Option<String>> {
    let mut buffer = [0u16; 128];
    let mut size = size_of_val(&buffer) as u32;
    let status = unsafe {
        RegGetValueW(
            key.0,
            null(),
            wide(OWNER_VALUE).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match status {
        ERROR_SUCCESS => Ok(Some(string_from_wide(&buffer))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        other => Err(OutputError::Io(std::io::Error::from_raw_os_error(
            other as i32,
        ))),
    }
}

// Only for this call's newly generated and registered devnode. Read-only
// inventory must never create hardware keys, even on an unowned controller.
fn mark_new_controller(info: &SP_DEVINFO_DATA, value: &str) -> Result<()> {
    let mut raw = null_mut();
    cm_result(unsafe {
        CM_Open_DevNode_Key(
            info.DevInst,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            0,
            RegDisposition_OpenAlways,
            &mut raw,
            CM_REGISTRY_HARDWARE,
        )
    })
    .map_err(|e| OutputError::Blocked(format!("Create USBIP controller hardware key: {e}")))?;
    write_new_owner(&OwnerKey(raw), value)
}

fn write_new_owner(key: &OwnerKey, value: &str) -> Result<()> {
    if read_owner(key)?.is_some() {
        return Err(OutputError::Blocked(
            "New controller already has an ownership marker".into(),
        ));
    }
    let data = wide(value);
    let status = unsafe {
        RegSetValueExW(
            key.0,
            wide(OWNER_VALUE).as_ptr(),
            0,
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };
    if status == ERROR_SUCCESS {
        if read_owner(key)?.as_deref() != Some(value) {
            return Err(OutputError::Blocked(
                "Could not verify new controller ownership".into(),
            ));
        }
        Ok(())
    } else {
        Err(OutputError::Io(std::io::Error::from_raw_os_error(
            status as i32,
        )))
    }
}

fn open_node(id: &str) -> Result<(DeviceSet, SP_DEVINFO_DATA)> {
    let set = DeviceSet::empty()?;
    let mut info = new_devinfo();
    bool_result(unsafe {
        SetupDiOpenDeviceInfoW(set.0, wide(id).as_ptr(), null_mut(), 0, &mut info)
    })?;
    Ok((set, info))
}

fn installed_inf_hash(set: &DeviceSet, info: &SP_DEVINFO_DATA) -> Result<Option<String>> {
    let filename = string_from_wide(&device_property(set, info, &DEVPKEY_Device_DriverInfPath)?);
    if filename.is_empty() {
        return Ok(None);
    }
    if !filename
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
        || !filename.to_ascii_lowercase().ends_with(".inf")
    {
        return Err(OutputError::Blocked(
            "installed INF property is not a simple filename".into(),
        ));
    }
    let mut directory = [0u16; 1024];
    let length = unsafe { GetWindowsDirectoryW(directory.as_mut_ptr(), directory.len() as u32) };
    if length == 0 || length as usize >= directory.len() {
        return Err(last_error());
    }
    let path = PathBuf::from(string_from_wide(&directory))
        .join("INF")
        .join(filename);
    Ok(Some(format!("{:x}", Sha256::digest(std::fs::read(path)?))))
}

pub(crate) fn inspect() -> Result<DriverInventory> {
    let set = DeviceSet::new(unsafe {
        SetupDiGetClassDevsW(&USB_CLASS, null(), null_mut(), DIGCF_PRESENT)
    })?;
    let mut inventory = DriverInventory::default();
    for index in 0.. {
        let mut info = new_devinfo();
        if unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut info) } == 0 {
            if unsafe { GetLastError() } == ERROR_NO_MORE_ITEMS {
                break;
            }
            return Err(last_error());
        }
        let hardware_ids = strings_from_wide(&property(&set, &info, SPDRP_HARDWAREID)?);
        let filters = strings_from_wide(&property(&set, &info, SPDRP_UPPERFILTERS)?);
        let stack = strings_from_wide(&device_property(&set, &info, &DEVPKEY_Device_Stack)?);
        if filters
            .iter()
            .any(|f| f.eq_ignore_ascii_case("usbip2_filter"))
            || stack
                .iter()
                .any(|f| f.eq_ignore_ascii_case(r"\Driver\usbip2_filter"))
        {
            inventory.global_filter_present = true;
        }
        if !hardware_ids
            .iter()
            .any(|h| h.eq_ignore_ascii_case(HARDWARE_ID))
        {
            continue;
        }
        let instance_id = device_id(info.DevInst)?;
        let mut hubs = Vec::new();
        for child in children(info.DevInst)? {
            let child_id = device_id(child)?;
            let (child_set, child_info) = open_node(&child_id)?;
            let child_hardware =
                strings_from_wide(&property(&child_set, &child_info, SPDRP_HARDWAREID)?);
            if !child_hardware
                .iter()
                .any(|h| h.to_ascii_uppercase().starts_with(r"USB\ROOT_HUB"))
            {
                return Err(OutputError::Blocked(
                    "USBIP controller has an unexpected non-hub child".into(),
                ));
            }
            hubs.push(HubNode {
                instance_id: child_id,
                parent_instance_id: instance_id.clone(),
                upper_filters: strings_from_wide(&property(
                    &child_set,
                    &child_info,
                    SPDRP_UPPERFILTERS,
                )?),
                children: children(child)?
                    .into_iter()
                    .map(device_id)
                    .collect::<Result<_>>()?,
            });
        }
        inventory.controllers.push(ControllerNode {
            instance_id,
            hardware_ids,
            service: string_from_wide(&property(&set, &info, SPDRP_SERVICE)?),
            owner_id: owner_value(&set, &info)?,
            driver_version: string_from_wide(&device_property(
                &set,
                &info,
                &DEVPKEY_Device_DriverVersion,
            )?),
            driver_inf_sha256: installed_inf_hash(&set, &info)?,
            hubs,
        });
    }
    inventory
        .controllers
        .sort_by(|a, b| a.instance_id.cmp(&b.instance_id));
    Ok(inventory)
}

pub(crate) struct SidecarJob {
    _handle: Handle,
}
impl SidecarJob {
    pub(crate) fn assign(child: &std::process::Child) -> Result<Self> {
        let job = Handle::new(unsafe { CreateJobObjectW(null(), null()) })?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        bool_result(unsafe {
            SetInformationJobObject(
                job.raw(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&limits) as u32,
            )
        })?;
        bool_result(unsafe { AssignProcessToJobObject(job.raw(), child.as_raw_handle()) })?;
        Ok(Self { _handle: job })
    }
}

struct MutationGate(Handle);
impl MutationGate {
    fn acquire(installation_id: &str) -> Result<Self> {
        let name = wide(format!(r"Global\JoyCon2Bridge-{installation_id}"));
        let handle = Handle::new(unsafe { CreateMutexW(null(), 0, name.as_ptr()) })?;
        match unsafe { WaitForSingleObject(handle.raw(), 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            WAIT_TIMEOUT => Err(OutputError::Busy),
            _ => Err(last_error()),
        }
    }
}
impl Drop for MutationGate {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0.raw());
        }
    }
}

fn exact_interface(instance_id: &str) -> Result<String> {
    let set = DeviceSet::new(unsafe {
        SetupDiGetClassDevsW(
            &VHCI_INTERFACE,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    })?;
    let mut found = Vec::new();
    for index in 0.. {
        let mut interface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        if unsafe {
            SetupDiEnumDeviceInterfaces(set.0, null(), &VHCI_INTERFACE, index, &mut interface)
        } == 0
        {
            if unsafe { GetLastError() } == ERROR_NO_MORE_ITEMS {
                break;
            }
            return Err(last_error());
        }
        let mut required = 0;
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set.0,
                &interface,
                null_mut(),
                0,
                &mut required,
                null_mut(),
            );
        }
        if !(8..=65536).contains(&required) {
            return Err(OutputError::Protocol(
                "invalid device interface detail size".into(),
            ));
        }
        // u64 allocation gives native alignment; UTF-16 DevicePath starts at byte 4.
        let mut storage = vec![0u64; (required as usize).div_ceil(8)];
        let detail = storage
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        let mut info = new_devinfo();
        unsafe {
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        }
        bool_result(unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set.0,
                &interface,
                detail,
                required,
                null_mut(),
                &mut info,
            )
        })?;
        if device_id(info.DevInst)?.eq_ignore_ascii_case(instance_id) {
            let path = unsafe {
                std::slice::from_raw_parts(
                    (*detail).DevicePath.as_ptr(),
                    (required as usize - 4) / 2,
                )
            };
            found.push(string_from_wide(path));
        }
    }
    if found.len() != 1 {
        return Err(OutputError::Blocked(
            "recorded controller has no unique device interface".into(),
        ));
    }
    Ok(found.remove(0))
}

fn open_controller(instance_id: &str) -> Result<Handle> {
    let path = exact_interface(instance_id)?;
    Handle::new(unsafe {
        CreateFileW(
            wide(path).as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    })
}

fn ioctl(
    handle: &Handle,
    code: u32,
    input: *const u8,
    input_size: u32,
    output: *mut u8,
    output_size: u32,
) -> Result<u32> {
    let mut returned = 0;
    bool_result(unsafe {
        DeviceIoControl(
            handle.raw(),
            code,
            input.cast(),
            input_size,
            output.cast(),
            output_size,
            &mut returned,
            null_mut(),
        )
    })?;
    Ok(returned)
}

pub(crate) struct WindowsAttacher {
    ledger: OwnershipLedger,
    active: BTreeMap<i32, Attachment>,
}

impl WindowsAttacher {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let ledger = OwnershipLedger::load(path)?;
        let inventory = inspect()?;
        let (_, hub) = owned_nodes(&inventory, &ledger)?;
        if inventory.global_filter_present
            || !hub
                .upper_filters
                .iter()
                .any(|f| f.eq_ignore_ascii_case(FILTER_SERVICE))
        {
            return Err(OutputError::Blocked(
                "scoped filter is not exclusively configured on the recorded hub".into(),
            ));
        }
        let (set, info) = open_node(&ledger.hub_instance_id)?;
        let stack = strings_from_wide(&device_property(&set, &info, &DEVPKEY_Device_Stack)?);
        if !stack
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&format!(r"\Driver\{FILTER_SERVICE}")))
        {
            return Err(OutputError::Blocked("scoped filter is not loaded; complete explicit provisioning or the requested restart".into()));
        }
        Ok(Self {
            ledger,
            active: BTreeMap::new(),
        })
    }
}

impl UsbIpAttacher for WindowsAttacher {
    fn attach(&mut self, endpoint: std::net::SocketAddr, bus_id: &str) -> Result<Attachment> {
        let _gate = MutationGate::acquire(&self.ledger.installation_id)?;
        owned_nodes(&inspect()?, &self.ledger)?;
        let handle = open_controller(&self.ledger.controller_instance_id)?;
        let mut request = PluginRequest::new(endpoint, bus_id)?.wire_bytes();
        let length = request.len() as u32;
        let returned = ioctl(
            &handle,
            IOCTL_PLUGIN_ONCE,
            request.as_ptr(),
            length,
            request.as_mut_ptr(),
            length,
        )?;
        let returned = returned as usize;
        if returned > request.len() {
            return Err(OutputError::Protocol(
                "oversized USBIP attachment result".into(),
            ));
        }
        let port = plugin_port(&request[..returned])?;
        let rows = imported_locations(&handle)?;
        let row = rows
            .iter()
            .find(|row| {
                row.port == port
                    && row.bus_id == bus_id
                    && row.host == endpoint.ip().to_string()
                    && row.service == endpoint.port().to_string()
            })
            .ok_or_else(|| {
                OutputError::Blocked(
                    "new USBIP attachment is absent or changed in the controller inventory".into(),
                )
            })?;
        let location_hash = row.location_hash;
        let attachment = Attachment {
            controller_instance_id: self.ledger.controller_instance_id.clone(),
            bus_id: bus_id.into(),
            port,
            location_hash,
        };
        self.active.insert(attachment.port, attachment.clone());
        Ok(attachment)
    }

    fn detach(&mut self, attachment: &Attachment) -> Result<()> {
        if self.active.get(&attachment.port) != Some(attachment) || attachment.port <= 0 {
            return Err(OutputError::Blocked(
                "detach does not identify a successful attachment owned by this output session"
                    .into(),
            ));
        }
        let _gate = MutationGate::acquire(&self.ledger.installation_id)?;
        owned_nodes(&inspect()?, &self.ledger)?;
        let handle = open_controller(&self.ledger.controller_instance_id)?;
        let current = imported_locations(&handle)?;
        if let Some(row) = current.iter().find(|row| row.port == attachment.port) {
            if row.location_hash != attachment.location_hash || row.bus_id != attachment.bus_id {
                return Err(OutputError::Blocked(
                    "USBIP port was reused by another attachment".into(),
                ));
            }
            let mut request = [8u32, attachment.port as u32];
            let pointer = request.as_mut_ptr().cast::<u8>();
            ioctl(&handle, IOCTL_PLUGOUT, pointer, 8, pointer, 8)?;
        }
        self.active.remove(&attachment.port);
        Ok(())
    }
}

fn imported_locations(handle: &Handle) -> Result<Vec<ImportedLocation>> {
    let mut buffer = import_inventory_buffer();
    let length = buffer.len() as u32;
    let pointer = buffer.as_mut_ptr();
    let returned = ioctl(handle, IOCTL_GET_IMPORTED, pointer, length, pointer, length)? as usize;
    if returned > buffer.len() {
        return Err(OutputError::Protocol(
            "invalid USBIP import inventory size".into(),
        ));
    }
    parse_imported_locations(&buffer[..returned])
}

fn require_admin() -> Result<()> {
    let mut token = null_mut();
    bool_result(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
    let token = Handle::new(token)?;
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0;
    bool_result(unsafe {
        GetTokenInformation(
            token.raw(),
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of_val(&elevation) as u32,
            &mut returned,
        )
    })?;
    if elevation.TokenIsElevated == 0 {
        return Err(OutputError::Blocked(
            "provisioning requires an explicitly elevated helper process".into(),
        ));
    }
    Ok(())
}

fn verify_trust(path: &Path) -> Result<()> {
    let path = wide(path);
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let status = unsafe {
        WinVerifyTrust(
            null_mut(),
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast(),
        )
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            null_mut(),
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast(),
        );
    }
    if status != 0 {
        return Err(OutputError::Blocked(format!(
            "Windows signature verification failed: 0x{:08x}",
            status as u32
        )));
    }
    Ok(())
}

fn stage_signed_ude(path: &Path) -> Result<()> {
    let inf = wide(path.join("usbip2_ude.inf"));
    let mut signer = SP_INF_SIGNER_INFO_V2_W {
        cbSize: size_of::<SP_INF_SIGNER_INFO_V2_W>() as u32,
        ..Default::default()
    };
    bool_result(unsafe { SetupVerifyInfFileW(inf.as_ptr(), null(), &mut signer) })?;
    let mut destination = [0u16; 1024];
    let ok = unsafe {
        SetupCopyOEMInfW(
            inf.as_ptr(),
            null(),
            SPOST_PATH,
            SP_COPY_NOOVERWRITE,
            destination.as_mut_ptr(),
            destination.len() as u32,
            null_mut(),
            null_mut(),
        )
    };
    if ok == 0 && unsafe { GetLastError() } != ERROR_FILE_EXISTS {
        return Err(last_error());
    }
    Ok(())
}

fn fresh_token() -> Result<String> {
    let mut random = [0u8; 16];
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            random.as_mut_ptr(),
            random.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(OutputError::Blocked("Windows random source failed".into()));
    }
    Ok(random.iter().map(|b| format!("{b:02x}")).collect())
}

fn write_ledger(path: &Path, ledger: &OwnershipLedger) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("pending.json");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    file.write_all(&serde_json::to_vec_pretty(ledger)?)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temp, path)?;
    Ok(())
}

fn create_controller(bundle: &Path, ledger_path: &Path) -> Result<OwnershipLedger> {
    let token = fresh_token()?;
    let set = DeviceSet::empty()?;
    let mut info = new_devinfo();
    bool_result(unsafe {
        SetupDiCreateDeviceInfoW(
            set.0,
            wide("USB").as_ptr(),
            &USB_CLASS,
            wide("JoyCon2 Bridge owned USBIP controller").as_ptr(),
            null_mut(),
            DICD_GENERATE_ID,
            &mut info,
        )
    })?;
    let mut ids = wide(HARDWARE_ID);
    ids.push(0);
    bool_result(unsafe {
        SetupDiSetDeviceRegistryPropertyW(
            set.0,
            &mut info,
            SPDRP_HARDWAREID,
            ids.as_ptr().cast(),
            (ids.len() * 2) as u32,
        )
    })?;
    bool_result(unsafe { SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set.0, &info) })?;
    let mut journal_created = false;
    let journal = ledger_path.with_extension("creation.json");
    let id = device_id(info.DevInst)?;
    let work = (|| -> Result<OwnershipLedger> {
        mark_new_controller(&info, &token)
            .map_err(|e| OutputError::Blocked(format!("Mark new USBIP controller: {e}")))?;
        // Persist recovery identity before a driver can start. It is not a success ledger.

        if let Some(parent) = journal.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&journal)?;
        journal_created = true;
        file.write_all(&serde_json::to_vec_pretty(&serde_json::json!({"application_id":APP_ID,"installation_id":token,"controller_instance_id":id,"status":"pending_creation"}))?)?;
        file.sync_all()?;
        drop(file);
        let mut params = SP_DEVINSTALL_PARAMS_W {
            cbSize: size_of::<SP_DEVINSTALL_PARAMS_W>() as u32,
            ..Default::default()
        };
        bool_result(unsafe { SetupDiGetDeviceInstallParamsW(set.0, &info, &mut params) })?;
        params.Flags |= DI_ENUMSINGLEINF;
        let inf_path = wide(bundle.join("usbip2_ude.inf"));
        if inf_path.len() > params.DriverPath.len() {
            return Err(OutputError::InvalidConfig(
                "driver bundle path is too long".into(),
            ));
        }
        params.DriverPath[..inf_path.len()].copy_from_slice(&inf_path);
        bool_result(unsafe { SetupDiSetDeviceInstallParamsW(set.0, &info, &params) })?;
        bool_result(unsafe { SetupDiBuildDriverInfoList(set.0, &mut info, SPDIT_COMPATDRIVER) })?;
        let mut driver = SP_DRVINFO_DATA_V2_W {
            cbSize: size_of::<SP_DRVINFO_DATA_V2_W>() as u32,
            ..Default::default()
        };
        bool_result(unsafe {
            SetupDiEnumDriverInfoW(set.0, &info, SPDIT_COMPATDRIVER, 0, &mut driver)
        })?;
        let mut reboot = 0;
        bool_result(unsafe {
            DiInstallDevice(
                null_mut(),
                set.0,
                &info,
                &driver,
                DIIDFLAG_NOFINISHINSTALLUI,
                &mut reboot,
            )
        })?;
        if reboot != 0 {
            return Err(OutputError::Blocked(format!(
                "new controller {id} requires a Windows restart; creation journal retained"
            )));
        }
        let started = Instant::now();
        loop {
            let inventory = inspect()?;
            if let Some(node) = inventory.controllers.iter().find(|c| {
                c.instance_id.eq_ignore_ascii_case(&id)
                    && c.hubs.len() == 1
                    && c.driver_version == PNP_DRIVER_VERSION
            }) {
                let ledger = OwnershipLedger {
                    schema_version: LEDGER_VERSION,
                    application_id: APP_ID.into(),
                    installation_id: token.clone(),
                    controller_instance_id: id.clone(),
                    hub_instance_id: node.hubs[0].instance_id.clone(),
                    filter_service: FILTER_SERVICE.into(),
                    filter_sha256: FILTER_SHA256.into(),
                    driver_version: DRIVER_VERSION.into(),
                };
                owned_nodes(&inventory, &ledger)?;
                write_ledger(ledger_path, &ledger)?;
                let _ = std::fs::remove_file(&journal);
                return Ok(ledger);
            }
            if started.elapsed() > Duration::from_secs(10) {
                return Err(OutputError::Timeout("owned virtual root hub creation"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    })();
    if work.is_err() {
        // Only the devnode created in this invocation is eligible for rollback.
        if children(info.DevInst).is_ok_and(|nodes| {
            nodes
                .iter()
                .all(|&n| children(n).is_ok_and(|c| c.is_empty()))
        }) && unsafe { SetupDiCallClassInstaller(DIF_REMOVE, set.0, &info) } != 0
            && journal_created
            && matches!(exact_node_exists(&id), Ok(false))
        {
            // A confirmed rollback must not prevent the next create_new retry.
            let _ = std::fs::remove_file(journal);
        }
    }
    work
}

fn ensure_filter_service(bundle: &Path) -> Result<()> {
    let mut directory = [0u16; 1024];
    let length = unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) };
    if length == 0 || length as usize >= directory.len() {
        return Err(last_error());
    }
    let filename = format!("{FILTER_SERVICE}_{}.sys", &FILTER_SHA256[..8]);
    let target = PathBuf::from(string_from_wide(&directory))
        .join("drivers")
        .join(&filename);
    if !target.exists() {
        let mut destination = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        let data = std::fs::read(bundle.join("usbip2_filter.sys"))?;
        destination.write_all(&data)?;
        destination.sync_all()?;
    }
    if format!("{:x}", Sha256::digest(std::fs::read(&target)?)) != FILTER_SHA256 {
        return Err(OutputError::Blocked(
            "existing scoped filter image has unexpected bytes".into(),
        ));
    }
    verify_trust(&target)?;
    let manager = unsafe {
        OpenSCManagerW(
            null(),
            null(),
            SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE,
        )
    };
    if manager.is_null() {
        return Err(last_error());
    }
    let manager = ServiceHandle(manager);
    let service_name = wide(FILTER_SERVICE);
    let binary = format!(r"\SystemRoot\System32\drivers\{filename}");
    let service = unsafe { OpenServiceW(manager.0, service_name.as_ptr(), SERVICE_QUERY_CONFIG) };
    if !service.is_null() {
        let service = ServiceHandle(service);
        let mut required = 0;
        unsafe {
            QueryServiceConfigW(service.0, null_mut(), 0, &mut required);
        }
        if required == 0 || required > 65536 {
            return Err(OutputError::Blocked(
                "unexpected scoped service configuration size".into(),
            ));
        }
        let mut buffer = vec![0u64; (required as usize).div_ceil(8)];
        let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        bool_result(unsafe { QueryServiceConfigW(service.0, config, required, &mut required) })?;
        // Read only inside the API-returned bounded allocation.
        let offset = unsafe { (*config).lpBinaryPathName as usize }
            .checked_sub(buffer.as_ptr() as usize)
            .ok_or_else(|| OutputError::Blocked("invalid service image path".into()))?;
        if offset >= required as usize {
            return Err(OutputError::Blocked(
                "service image path leaves configuration".into(),
            ));
        }
        let path = unsafe {
            std::slice::from_raw_parts((*config).lpBinaryPathName, (required as usize - offset) / 2)
        };
        if !string_from_wide(path).eq_ignore_ascii_case(&binary)
            || unsafe { (*config).dwServiceType } != SERVICE_KERNEL_DRIVER
            || unsafe { (*config).dwStartType } != SERVICE_DEMAND_START
        {
            return Err(OutputError::Blocked(
                "scoped service name is already owned by a different configuration".into(),
            ));
        }
    } else {
        if unsafe { GetLastError() } != ERROR_SERVICE_DOES_NOT_EXIST {
            return Err(last_error());
        }
        let service = unsafe {
            CreateServiceW(
                manager.0,
                service_name.as_ptr(),
                wide("JoyCon2 Bridge scoped USBIP filter").as_ptr(),
                SERVICE_QUERY_CONFIG,
                SERVICE_KERNEL_DRIVER,
                SERVICE_DEMAND_START,
                SERVICE_ERROR_NORMAL,
                wide(binary).as_ptr(),
                null(),
                null_mut(),
                null(),
                null(),
                null(),
            )
        };
        if service.is_null() {
            return Err(last_error());
        }
        drop(ServiceHandle(service));
    }
    Ok(())
}

fn set_filters(hub: u32, filters: &[String]) -> Result<()> {
    let mut value = Vec::new();
    for filter in filters {
        value.extend(wide(filter));
    }
    value.push(0);
    cm_result(unsafe {
        CM_Set_DevNode_Registry_PropertyW(
            hub,
            CM_DRP_UPPERFILTERS,
            if filters.is_empty() {
                null()
            } else {
                value.as_ptr().cast()
            },
            if filters.is_empty() {
                0
            } else {
                (value.len() * 2) as u32
            },
            0,
        )
    })
}

fn restart_empty_hub(ledger: &OwnershipLedger) -> Result<bool> {
    let inventory = inspect()?;
    let (_, hub) = owned_nodes(&inventory, ledger)?;
    if !hub.children.is_empty()
        || !imported_locations(&open_controller(&ledger.controller_instance_id)?)?.is_empty()
    {
        return Err(OutputError::Blocked(
            "owned hub acquired devices before restart".into(),
        ));
    }
    let (set, info) = open_node(&ledger.hub_instance_id)?;
    let params = SP_PROPCHANGE_PARAMS {
        ClassInstallHeader: SP_CLASSINSTALL_HEADER {
            cbSize: size_of::<SP_CLASSINSTALL_HEADER>() as u32,
            InstallFunction: DIF_PROPERTYCHANGE,
        },
        StateChange: DICS_PROPCHANGE,
        Scope: DICS_FLAG_CONFIGSPECIFIC,
        HwProfile: 0,
    };
    bool_result(unsafe {
        SetupDiSetClassInstallParamsW(
            set.0,
            &info,
            &params.ClassInstallHeader,
            size_of_val(&params) as u32,
        )
    })?;
    bool_result(unsafe { SetupDiCallClassInstaller(DIF_PROPERTYCHANGE, set.0, &info) })?;
    let mut install = SP_DEVINSTALL_PARAMS_W {
        cbSize: size_of::<SP_DEVINSTALL_PARAMS_W>() as u32,
        ..Default::default()
    };
    bool_result(unsafe { SetupDiGetDeviceInstallParamsW(set.0, &info, &mut install) })?;
    if install.Flags & (DI_NEEDREBOOT | DI_NEEDRESTART) != 0 {
        return Ok(true);
    }
    let mut status = 0;
    let mut problem = 0;
    cm_result(unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, info.DevInst, 0) })?;
    if problem != 0 || status & DN_STARTED == 0 {
        return Err(OutputError::Blocked(format!(
            "owned hub did not start after scoped change (problem {problem})"
        )));
    }
    Ok(false)
}

fn exact_node_exists(id: &str) -> Result<bool> {
    let set = DeviceSet::empty()?;
    let mut info = new_devinfo();
    let found =
        unsafe { SetupDiOpenDeviceInfoW(set.0, wide(id).as_ptr(), null_mut(), 0, &mut info) };
    if found != 0 {
        return Ok(true);
    }
    match unsafe { GetLastError() } {
        ERROR_NO_SUCH_DEVINST | ERROR_NO_SUCH_DEVICE => Ok(false),
        _ => Err(last_error()),
    }
}

fn remove_owned_controller(ledger: &OwnershipLedger) -> Result<bool> {
    let (set, info) = open_node(&ledger.controller_instance_id)?;
    let inventory = inspect()?;
    plan(&inventory, Some(ledger), InstallIntent::Remove)?;
    let (_, hub) = owned_nodes(&inventory, ledger)?;
    if !hub.children.is_empty()
        || !imported_locations(&open_controller(&ledger.controller_instance_id)?)?.is_empty()
    {
        return Err(OutputError::Blocked(
            "owned controller still carries imported devices".into(),
        ));
    }
    // Validate the marker and sole empty hub on the actual handle used below.
    // A user-editable file or a matching hardware ID alone grants no authority.
    let child_nodes = children(info.DevInst)?;
    if owner_value(&set, &info)?.as_ref() != Some(&ledger.installation_id)
        || !device_id(info.DevInst)?.eq_ignore_ascii_case(&ledger.controller_instance_id)
        || child_nodes.len() != 1
        || !device_id(child_nodes[0])?.eq_ignore_ascii_case(&ledger.hub_instance_id)
        || !children(child_nodes[0])?.is_empty()
    {
        return Err(OutputError::Blocked(
            "owned controller or its empty virtual hub changed before removal".into(),
        ));
    }
    // DIF_REMOVE on the controller alone can strand the filtered virtual hub.
    // DiUninstallDevice includes child devnodes (also absent ones on Windows
    // 11). Its success only proves parent removal, so check both IDs in apply.
    let mut restart = 0;
    bool_result(unsafe { DiUninstallDevice(null_mut(), set.0, &info, 0, &mut restart) })?;
    Ok(restart != 0)
}

// Pin the reviewed ledger from comparison through cleanup. An elevated helper
// must never reopen a swapped pathname to delete it after device removal.
struct RemovalLedger(std::fs::File);

impl RemovalLedger {
    fn open(path: &Path, expected: &OwnershipLedger) -> Result<Self> {
        let file = OpenOptions::new()
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        bool_result(unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) })?;
        if info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0
            || info.nNumberOfLinks != 1
            || file.metadata()?.len() > 16 * 1024
            || serde_json::from_reader::<_, OwnershipLedger>(&file)? != *expected
        {
            return Err(OutputError::Blocked(
                "ownership ledger changed or is not a dedicated regular file".into(),
            ));
        }
        Ok(Self(file))
    }

    fn finalize(self) -> Result<()> {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        bool_result(unsafe {
            SetFileInformationByHandle(
                self.0.as_raw_handle(),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                size_of_val(&disposition) as u32,
            )
        })
    }
}

pub(crate) fn apply(
    candidate: &InstallPlan,
    bundle_directory: &Path,
    ledger_path: &Path,
) -> Result<ApplyReport> {
    if cfg!(not(target_arch = "x86_64")) {
        return Err(OutputError::Unsupported(
            "initial signed package pin is Windows x64 only".into(),
        ));
    }
    require_admin()?;
    let _install_gate = MutationGate::acquire("provisioning")?;
    let _owned_gate = candidate
        .ownership
        .as_ref()
        .map(|l| MutationGate::acquire(&l.installation_id))
        .transpose()?;
    let observed = inspect()?;
    if observed != candidate.inventory {
        return Err(OutputError::Blocked(
            "device inventory changed after planning; inspect and plan again".into(),
        ));
    }
    let recomputed = plan(&observed, candidate.ownership.as_ref(), candidate.intent)?;
    if recomputed.actions != candidate.actions {
        return Err(OutputError::Blocked(
            "install plan was modified after policy evaluation".into(),
        ));
    }
    if candidate.intent == InstallIntent::Remove {
        let ledger = candidate
            .ownership
            .as_ref()
            .ok_or_else(|| OutputError::Blocked("removal needs ownership".into()))?;
        let held_ledger = RemovalLedger::open(ledger_path, ledger)?;
        let bookkeeping_only = matches!(
            candidate.actions.as_slice(),
            [InstallAction::FinalizeAbsentOwnership { .. }]
        );
        let restart_required = if bookkeeping_only {
            false
        } else {
            remove_owned_controller(ledger)?
        };
        if restart_required {
            let mut retained_resources = candidate.retained_resources.clone();
            retained_resources.push("Ownership ledger retained until the requested Windows restart; run driver remove afterward to finalize only the absent instance's bookkeeping".into());
            return Ok(ApplyReport {
                ownership: Some(ledger.clone()),
                restart_required: true,
                retained_resources,
            });
        }
        // A present-only inventory cannot distinguish a removed instance from a
        // disabled or phantom instance. This targeted lookup must prove absence
        // before erasing the only ownership evidence, including after a reboot.
        if exact_node_exists(&ledger.controller_instance_id)?
            || exact_node_exists(&ledger.hub_instance_id)?
        {
            return Err(OutputError::Blocked(
                "recorded device instance still exists; ownership ledger retained for explicit recovery".into(),
            ));
        }
        held_ledger.finalize()?;
        return Ok(ApplyReport {
            ownership: None,
            restart_required: false,
            retained_resources: candidate.retained_resources.clone(),
        });
    }
    let bundle = bundle_directory.canonicalize()?;
    // Hold read-only, non-delete-sharing handles through verification and install.
    let _file_guards = DRIVER_FILES
        .iter()
        .map(|(name, _)| {
            OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(bundle.join(name))
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    verify_bundle(&bundle)?;
    verify_trust(&bundle.join("usbip2_ude.cat"))?;
    verify_trust(&bundle.join("usbip2_filter.sys"))?;
    let ledger = if let Some(existing) = &candidate.ownership {
        if OwnershipLedger::load(ledger_path)? != *existing {
            return Err(OutputError::Blocked("ledger changed after planning".into()));
        }
        existing.clone()
    } else {
        if ledger_path.exists() {
            return Err(OutputError::Blocked(
                "ownership ledger appeared after planning".into(),
            ));
        }
        if ledger_path.with_extension("creation.json").try_exists()? {
            return Err(OutputError::Blocked(
                "Incomplete USBIP setup. Inspect driver-ledger.creation.json before retrying."
                    .into(),
            ));
        }
        stage_signed_ude(&bundle)
            .map_err(|e| OutputError::Blocked(format!("Stage signed UDE package: {e}")))?;
        create_controller(&bundle, ledger_path)
            .map_err(|e| OutputError::Blocked(format!("Create virtual USBIP controller: {e}")))?
    };
    let new_gate = if candidate.ownership.is_none() {
        Some(MutationGate::acquire(&ledger.installation_id)?)
    } else {
        None
    };
    let before = inspect()?;
    plan(&before, Some(&ledger), InstallIntent::Provision)?;
    let (_, hub) = owned_nodes(&before, &ledger)?;
    if !hub.children.is_empty() {
        return Err(OutputError::Blocked(
            "owned hub is busy before filter registration".into(),
        ));
    }
    ensure_filter_service(&bundle)?;
    let previous = hub.upper_filters.clone();
    let mut filters = previous.clone();
    if !filters
        .iter()
        .any(|f| f.eq_ignore_ascii_case(FILTER_SERVICE))
    {
        filters.push(FILTER_SERVICE.into());
    }
    let node = locate(&ledger.hub_instance_id)?;
    set_filters(node, &filters)?;
    let result = restart_empty_hub(&ledger);
    let restart_required = match result {
        Ok(restart) => restart,
        Err(error) => {
            // Roll back exactly the captured list on this owned hub; never a class key.
            let rollback = set_filters(node, &previous).and_then(|_| restart_empty_hub(&ledger));
            return Err(OutputError::Blocked(format!(
                "scoped filter start failed: {error}; rollback: {rollback:?}; ownership ledger retained"
            )));
        }
    };
    drop(new_gate);
    Ok(ApplyReport {
        ownership: Some(ledger),
        restart_required,
        retained_resources: candidate.retained_resources.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_controller_key_is_unowned_and_marker_is_write_once() {
        assert_eq!(missing_owner_key(-536870396_i32 as u32).unwrap(), None);
        assert_eq!(missing_owner_key(ERROR_FILE_NOT_FOUND).unwrap(), None);
        assert!(missing_owner_key(ERROR_ACCESS_DENIED).is_err());
        // A disposable HKCU key exercises real registry I/O without touching PnP.
        let path = wide(format!(
            r"Software\JC2-owner-test-{}",
            fresh_token().unwrap()
        ));
        let mut raw = null_mut();
        assert_eq!(
            unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    path.as_ptr(),
                    0,
                    null(),
                    REG_OPTION_VOLATILE,
                    KEY_QUERY_VALUE | KEY_SET_VALUE,
                    null(),
                    &mut raw,
                    null_mut(),
                )
            },
            ERROR_SUCCESS
        );
        let key = OwnerKey(raw);
        assert_eq!(read_owner(&key).unwrap(), None);
        write_new_owner(&key, "first").unwrap();
        assert!(write_new_owner(&key, "second").is_err());
        assert_eq!(read_owner(&key).unwrap().as_deref(), Some("first"));
        drop(key);
        assert_eq!(
            unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, path.as_ptr()) },
            ERROR_SUCCESS
        );
    }

    #[test]
    fn ledger_cleanup_holds_and_deletes_only_the_verified_file() {
        let folder = std::env::temp_dir().join(format!("jc2-ledger-{}", fresh_token().unwrap()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("driver-ledger.json");
        let other = folder.join("other.json");
        let mut expected = OwnershipLedger {
            schema_version: LEDGER_VERSION,
            application_id: APP_ID.into(),
            installation_id: fresh_token().unwrap(),
            controller_instance_id: r"ROOT\USB\0001".into(),
            hub_instance_id: r"USB\ROOT_HUB30\OWNED".into(),
            filter_service: FILTER_SERVICE.into(),
            filter_sha256: FILTER_SHA256.into(),
            driver_version: DRIVER_VERSION.into(),
        };
        write_ledger(&path, &expected).unwrap();
        let original = expected.installation_id.clone();
        expected.installation_id = fresh_token().unwrap();
        assert!(RemovalLedger::open(&path, &expected).is_err());
        expected.installation_id = original;
        std::fs::hard_link(&path, &other).unwrap();
        assert!(RemovalLedger::open(&path, &expected).is_err());
        std::fs::remove_file(&other).unwrap();
        let held = RemovalLedger::open(&path, &expected).unwrap();
        assert!(std::fs::rename(&path, &other).is_err());
        drop(held); // Cancel/reboot must leave the record available.
        assert_eq!(OwnershipLedger::load(&path).unwrap(), expected);
        RemovalLedger::open(&path, &expected)
            .unwrap()
            .finalize()
            .unwrap();
        assert!(!path.try_exists().unwrap());
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn closing_job_terminates_the_owned_child_without_process_name_matching() {
        let mut child = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 30",
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("Windows inbox PowerShell");
        let job = SidecarJob::assign(&child).expect("assign owned test child to job");
        assert!(child.try_wait().unwrap().is_none());
        drop(job);
        assert_eq!(
            unsafe { WaitForSingleObject(child.as_raw_handle(), 5000) },
            WAIT_OBJECT_0
        );
        let _ = child.wait().unwrap();
    }
}
