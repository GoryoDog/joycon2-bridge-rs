//! Private Windows application state, using an object handle rather than a
//! path-based ACL mutation. No system, profile, or pre-existing parent ACL is
//! changed. Initial support is a dedicated directory below LocalAppData or the
//! process temporary directory; network, reparse, and unrelated directories fail.
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const MARKER: &str = "bridge-state-owner.txt";
const APPLICATION: &str = "org.goryodog.joycon2-bridge-rs";
const SYSTEM_SID: &str = "S-1-5-18";
const ADMINISTRATORS_SID: &str = "S-1-5-32-544";

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this guard owns a non-null, non-pseudo Windows handle.
        unsafe { CloseHandle(self.0) };
    }
}

struct LocalAllocation(*mut core::ffi::c_void);
impl Drop for LocalAllocation {
    fn drop(&mut self) {
        // SAFETY: the Windows security APIs below allocate these with LocalAlloc.
        unsafe { LocalFree(self.0) };
    }
}

fn denied(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message.into())
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn status(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain(Some(0)).collect()
}

fn sid_string(sid: PSID) -> io::Result<String> {
    if sid.is_null() {
        return Err(denied("a Windows security descriptor has no SID"));
    }
    // SAFETY: callers retain the API-owned security descriptor/token buffer.
    check(unsafe { IsValidSid(sid) })?;
    let mut text = null_mut();
    check(unsafe { ConvertSidToStringSidW(sid, &mut text) })?;
    let _allocation = LocalAllocation(text.cast());
    let mut length = 0;
    // SAFETY: ConvertSidToStringSidW returns a valid NUL-terminated allocation.
    while unsafe { *text.add(length) } != 0 {
        length += 1;
    }
    Ok(String::from_utf16_lossy(unsafe {
        std::slice::from_raw_parts(text, length)
    }))
}

fn current_user_sid() -> io::Result<String> {
    let mut token = null_mut();
    check(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
    let token = Handle(token);
    let mut required = 0;
    // The first call only obtains the buffer size. The second call is checked.
    unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut required) };
    if required < size_of::<TOKEN_USER>() as u32 || required > 65_536 {
        return Err(denied("unexpected Windows user-token size"));
    }
    let mut buffer = vec![0u64; (required as usize).div_ceil(8)];
    check(unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            required,
            &mut required,
        )
    })?;
    // SAFETY: the aligned allocation contains TOKEN_USER and its SID as returned
    // by the successful GetTokenInformation call and lives through conversion.
    sid_string(unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid })
}

fn private_descriptor(user: &str) -> io::Result<LocalAllocation> {
    let sddl = wide(format!(
        "O:{user}D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"
    ));
    let mut descriptor = null_mut();
    check(unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        )
    })?;
    Ok(LocalAllocation(descriptor))
}

fn descriptor_dacl(descriptor: &LocalAllocation) -> io::Result<*mut ACL> {
    let mut present = 0;
    let mut defaulted = 0;
    let mut acl = null_mut();
    check(unsafe {
        GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted)
    })?;
    if present == 0 || acl.is_null() {
        return Err(denied("private directory requires a non-null DACL"));
    }
    Ok(acl)
}

fn open_directory(path: &Path, acl_access: bool) -> io::Result<Handle> {
    let access = FILE_READ_ATTRIBUTES
        | if acl_access {
            READ_CONTROL | WRITE_DAC
        } else {
            0
        };
    let handle = unsafe {
        CreateFileW(
            wide(path).as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let handle = Handle(handle);
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    check(unsafe { GetFileInformationByHandle(handle.0, &mut info) })?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0
    {
        return Err(denied(
            "private state paths cannot traverse reparse points or files",
        ));
    }
    Ok(handle)
}

fn security(handle: &Handle) -> io::Result<(LocalAllocation, String, *mut ACL)> {
    let mut owner = null_mut();
    let mut acl = null_mut();
    let mut descriptor = null_mut();
    status(unsafe {
        GetSecurityInfo(
            handle.0,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        )
    })?;
    let descriptor = LocalAllocation(descriptor);
    Ok((descriptor, sid_string(owner)?, acl))
}

fn verify_private_dacl(handle: &Handle, user: &str) -> io::Result<()> {
    let (descriptor, owner, acl) = security(handle)?;
    if owner != user && owner != ADMINISTRATORS_SID {
        return Err(denied(
            "state directory is owned by a different Windows identity",
        ));
    }
    let mut control = 0;
    let mut revision = 0;
    check(unsafe { GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) })?;
    if control & SE_DACL_PROTECTED == 0 || acl.is_null() {
        return Err(denied(
            "state directory does not have a protected private DACL",
        ));
    }
    let expected: BTreeSet<_> = [
        user.to_owned(),
        SYSTEM_SID.into(),
        ADMINISTRATORS_SID.into(),
    ]
    .into_iter()
    .collect();
    let mut found = BTreeSet::new();
    // SAFETY: GetSecurityInfo owns a valid ACL in descriptor for this scope.
    for index in 0..u32::from(unsafe { (*acl).AceCount }) {
        let mut ace = null_mut();
        check(unsafe { GetAce(acl, index, &mut ace) })?;
        let header = unsafe { &*ace.cast::<ACE_HEADER>() };
        // ACCESS_ALLOWED_ACE_TYPE is 0 in the Windows ACL format. Object,
        // conditional, inherited-only, or deny ACEs are not this exact contract.
        if header.AceType != 0
            || header.AceSize < size_of::<ACCESS_ALLOWED_ACE>() as u16
            || header.AceFlags & (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE) as u8
                != (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE) as u8
            || header.AceFlags & (INHERIT_ONLY_ACE | NO_PROPAGATE_INHERIT_ACE) as u8 != 0
        {
            return Err(denied("state directory has an unsupported access rule"));
        }
        let allowed = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
        if allowed.Mask != FILE_ALL_ACCESS {
            return Err(denied(
                "state directory access rule differs from the private contract",
            ));
        }
        let sid = std::ptr::addr_of!(allowed.SidStart).cast_mut().cast();
        let principal = sid_string(sid)?;
        if !expected.contains(&principal) || !found.insert(principal) {
            return Err(denied(
                "state directory grants access to an unexpected principal",
            ));
        }
    }
    if found != expected {
        return Err(denied(
            "state directory is missing a required private access rule",
        ));
    }
    Ok(())
}

fn normalized_local(path: &Path) -> io::Result<PathBuf> {
    if !path.is_absolute() {
        return Err(denied(
            "Windows state directory must be an absolute local path",
        ));
    }
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                    result.push(format!("{}:", char::from(drive)));
                }
                _ => {
                    return Err(denied(
                        "network and device namespace state paths are unsupported",
                    ));
                }
            },
            Component::RootDir => result.push(r"\"),
            Component::Normal(name) => {
                let units: Vec<_> = name.encode_wide().collect();
                if units.contains(&0) || units.contains(&(b':' as u16)) {
                    return Err(denied(
                        "state path contains an unsupported Windows filename",
                    ));
                }
                result.push(name);
            }
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(denied("parent traversal is unsupported in state paths"));
            }
        }
    }
    Ok(result)
}

fn same_windows_component(a: &OsStr, b: &OsStr) -> bool {
    fn folded(value: &OsStr) -> Vec<u16> {
        value
            .encode_wide()
            .map(|c| if (65..=90).contains(&c) { c + 32 } else { c })
            .collect()
    }
    folded(a) == folded(b)
}

fn relative_below(path: &Path, base: &Path) -> Option<Vec<OsString>> {
    let path_parts: Vec<_> = path.components().collect();
    let base_parts: Vec<_> = base.components().collect();
    if path_parts.len() <= base_parts.len()
        || !path_parts
            .iter()
            .zip(&base_parts)
            .all(|(a, b)| same_windows_component(a.as_os_str(), b.as_os_str()))
    {
        return None;
    }
    path_parts[base_parts.len()..]
        .iter()
        .map(|part| match part {
            Component::Normal(name) => Some(name.to_os_string()),
            _ => None,
        })
        .collect()
}

/// Creates or verifies one dedicated application state directory. Only the
/// current user, SYSTEM, and Administrators receive inheritable full access.
/// Existing unrelated nonempty directories are never adopted or ACL-modified.
pub fn ensure_private_directory(path: &Path) -> io::Result<()> {
    pin_private_directory(path).map(drop)
}

// Retain non-delete-sharing handles until elevated cleanup has finished.
pub(crate) fn pin_private_directory(path: &Path) -> io::Result<impl Sized> {
    let path = normalized_local(path)?;
    let local = directories::BaseDirs::new()
        .ok_or_else(|| denied("Windows local application-data directory is unavailable"))?
        .data_local_dir()
        .to_owned();
    let bases = [
        normalized_local(&local)?,
        normalized_local(&std::env::temp_dir())?,
    ];
    let (base, parts) = bases.iter().find_map(|base| relative_below(&path, base).map(|parts| (base, parts)))
        .ok_or_else(|| denied("choose a dedicated state directory below LocalAppData or the process temporary directory"))?;
    let user = current_user_sid()?;
    let descriptor = private_descriptor(&user)?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let mut current = PathBuf::new();
    let mut retained_handles = Vec::new();
    // Check and retain each existing ancestor without ever modifying its ACL.
    for component in base.components() {
        current.push(component.as_os_str());
        if current.has_root() {
            retained_handles.push(open_directory(&current, false)?);
        }
    }
    let mut leaf_created = false;
    for (index, name) in parts.iter().enumerate() {
        current.push(name);
        let created = unsafe { CreateDirectoryW(wide(&current).as_ptr(), &attributes) } != 0;
        if !created && unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            return Err(io::Error::last_os_error());
        }
        let leaf = index + 1 == parts.len();
        retained_handles.push(open_directory(&current, leaf)?);
        if leaf {
            leaf_created = created;
        }
    }
    let handle = retained_handles
        .last()
        .ok_or_else(|| denied("state path has no dedicated directory"))?;
    let marker = current.join(MARKER);
    let marker_contents = format!("{APPLICATION}\n{user}\n");
    let empty = fs::read_dir(&current)?.next().transpose()?.is_none();
    if !leaf_created && !empty {
        let metadata = fs::symlink_metadata(&marker)
            .map_err(|_| denied("existing nonempty directory is not registered as bridge state"))?;
        if !metadata.is_file()
            || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || metadata.len() > 512
            || fs::read_to_string(&marker)? != marker_contents
        {
            return Err(denied(
                "existing directory has no matching bridge state marker",
            ));
        }
        // A changed ACL requires explicit recovery; do not propagate an ACL
        // rewrite across an existing tree with potentially unrelated files.
        verify_private_dacl(handle, &user)?;
        return Ok(retained_handles);
    }
    let (_existing, owner, _) = security(handle)?;
    if owner != user && owner != ADMINISTRATORS_SID {
        return Err(denied(
            "empty state directory belongs to a different identity",
        ));
    }
    let acl = descriptor_dacl(&descriptor)?;
    status(unsafe {
        SetSecurityInfo(
            handle.0,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            acl,
            null(),
        )
    })?;
    verify_private_dacl(handle, &user)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&marker)?;
    file.write_all(marker_contents.as_bytes())?;
    file.sync_all()?;
    Ok(retained_handles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_state_directory_reopens_and_nested_capture_inherits_private_access() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        ensure_private_directory(&state).unwrap();
        let before = fs::read(state.join(MARKER)).unwrap();
        fs::write(state.join("engine.json"), b"temporary test token").unwrap();
        ensure_private_directory(&state).unwrap();
        let captures = state.join("captures");
        ensure_private_directory(&captures).unwrap();
        assert_eq!(before, fs::read(state.join(MARKER)).unwrap());
        verify_private_dacl(
            &open_directory(&state, true).unwrap(),
            &current_user_sid().unwrap(),
        )
        .unwrap();
        verify_private_dacl(
            &open_directory(&captures, true).unwrap(),
            &current_user_sid().unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn unrelated_nonempty_directory_is_not_adopted_or_rewritten() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("unrelated.txt"), b"unchanged").unwrap();
        assert!(ensure_private_directory(root.path()).is_err());
        assert_eq!(
            fs::read(root.path().join("unrelated.txt")).unwrap(),
            b"unchanged"
        );
        assert!(!root.path().join(MARKER).exists());
    }

    #[test]
    fn protected_state_acl_rejects_an_added_broad_principal() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        ensure_private_directory(&state).unwrap();
        let user = current_user_sid().unwrap();
        let mut descriptor = null_mut();
        let sddl = wide(format!(
            "O:{user}D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FR;;;BU)"
        ));
        check(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                null_mut(),
            )
        })
        .unwrap();
        let descriptor = LocalAllocation(descriptor);
        let handle = open_directory(&state, true).unwrap();
        status(unsafe {
            SetSecurityInfo(
                handle.0,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                descriptor_dacl(&descriptor).unwrap(),
                null(),
            )
        })
        .unwrap();
        assert!(ensure_private_directory(&state).is_err());
        // The test changed only its own temporary directory; no global ACL is readjusted.
    }
}
