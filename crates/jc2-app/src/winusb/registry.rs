//! Machine-scoped ownership, independent of editable per-user profiles. Use
//! the native HKLM view and its inherited administrator write permissions.
//! One value per instance. Inbox DWORDs remain compatible with RC4–6.
//! OEM bindings atomically persist phase, model, published name and hash.
use super::{Journal, Receipt, Record, windows::SetupApi};
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS,
            ERROR_SUCCESS, GetLastError, HANDLE, SetLastError,
        },
        System::{Registry::*, Threading::CreateMutexW},
    },
    core::w,
};

const PATH: *const u16 = w!(r"SOFTWARE\GoryoDog\JoyCon2Bridge\Bindings");
const ACCESS: u32 = KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY;

// The engine lock is per profile. Serialize HKLM and SetupAPI operations
// across profiles and sessions as well. Existence alone means busy.
pub(super) struct Exclusive(HANDLE);

impl Exclusive {
    pub fn acquire() -> Result<Self, String> {
        let handle = unsafe {
            SetLastError(ERROR_SUCCESS);
            CreateMutexW(null(), 0, w!(r"Global\GoryoDog.JoyCon2Bridge.Bindings"))
        };
        if handle.is_null() {
            return Err(format!("Lock UB500 setup: {}", io::Error::last_os_error()));
        }
        let guard = Self(handle);
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return Err("Wait for the other UB500 setup operation to finish.".into());
        }
        Ok(guard)
    }
}

impl Drop for Exclusive {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn check(status: u32) -> Result<(), String> {
    match status {
        ERROR_SUCCESS => Ok(()),
        _ => Err(format!(
            "Access the machine UB500 binding history as administrator: {}",
            io::Error::from_raw_os_error(status as i32)
        )),
    }
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open() -> Result<Option<Self>, String> {
        let mut key = null_mut();
        let status = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, PATH, 0, ACCESS, &mut key) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(status)?;
        Ok(Some(Self(key)))
    }

    fn create() -> Result<Self, String> {
        let mut key = null_mut();
        check(unsafe {
            RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                PATH,
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                ACCESS,
                null(),
                &mut key,
                null_mut(),
            )
        })?;
        Ok(Self(key))
    }
}

impl Journal for SetupApi {
    fn list(&self) -> Result<Vec<(String, Record)>, String> {
        let Some(key) = Key::open()? else {
            return Ok(vec![]);
        };
        let mut entries = Vec::new();
        for index in 0.. {
            let mut name = [0u16; 200];
            let mut len = name.len() as u32;
            let (mut kind, mut data, mut size) = (0, [0u8; 1024], 1024);
            let status = unsafe {
                RegEnumValueW(
                    key.0,
                    index,
                    name.as_mut_ptr(),
                    &mut len,
                    null(),
                    &mut kind,
                    data.as_mut_ptr(),
                    &mut size,
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            check(status)?;
            let invalid = "Invalid UB500 binding history.";
            if size as usize > data.len() || len as usize >= name.len() {
                return Err(invalid.into());
            }
            let id = String::from_utf16(&name[..len as usize]).map_err(|_| invalid)?;
            let receipt = decode(kind, &data[..size as usize])?;
            entries.push((id, receipt));
        }
        Ok(entries)
    }

    fn record(&self, id: &str, receipt: Record) -> Result<(), String> {
        let key = Key::create()?;
        let name: Vec<_> = id.encode_utf16().chain([0]).collect();
        let (kind, bytes) = encode(&receipt)?;
        check(unsafe {
            RegSetValueExW(
                key.0,
                name.as_ptr(),
                0,
                kind,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        })?;
        check(unsafe { RegFlushKey(key.0) })
    }

    fn forget(&self, id: &str) -> Result<(), String> {
        if let Some(key) = Key::open()? {
            let name: Vec<_> = id.encode_utf16().chain([0]).collect();
            match unsafe { RegDeleteValueW(key.0, name.as_ptr()) } {
                ERROR_FILE_NOT_FOUND => (),
                status => {
                    check(status)?;
                    check(unsafe { RegFlushKey(key.0) })?;
                }
            }
        }
        Ok(())
    }
}

fn encode(record: &Record) -> Result<(u32, Vec<u8>), String> {
    if let Some(oem) = &record.oem {
        oem.validate()?;
        Ok((
            REG_BINARY,
            serde_json::to_vec(record).map_err(|e| e.to_string())?,
        ))
    } else {
        Ok((REG_DWORD, (record.phase as u32).to_le_bytes().to_vec()))
    }
}

fn decode(kind: u32, data: &[u8]) -> Result<Record, String> {
    let invalid = "Invalid UB500 binding history.";
    match kind {
        REG_DWORD => {
            let phase = match u32::from_le_bytes(data.try_into().map_err(|_| invalid)?) {
                1 => Receipt::Binding,
                2 => Receipt::Owned,
                3 => Receipt::Restoring,
                _ => return Err(invalid.into()),
            };
            Ok(Record { phase, oem: None })
        }
        REG_BINARY => {
            let record: Record = serde_json::from_slice(data).map_err(|_| invalid)?;
            record.oem.as_ref().ok_or(invalid)?.validate()?;
            Ok(record)
        }
        _ => Err(invalid.into()),
    }
}

#[test]
fn binding_history_preserves_legacy_dwords_and_oem_identity() {
    let mut record = decode(REG_DWORD, &[2, 0, 0, 0]).unwrap();
    assert_eq!(record.phase, Receipt::Owned);
    assert_eq!(encode(&record).unwrap(), (REG_DWORD, vec![2, 0, 0, 0]));
    record.oem = Some(super::Oem {
        inf: "oem46.inf".into(),
        model: super::UB500.into(),
        digest: [255; 32],
    });
    let (kind, bytes) = encode(&record).unwrap();
    assert_eq!(kind, REG_BINARY);
    assert_eq!(decode(kind, &bytes).unwrap(), record);
    assert!(decode(kind, &bytes[1..]).is_err());
    assert!(decode(REG_DWORD, &[4, 0, 0, 0]).is_err());
}
