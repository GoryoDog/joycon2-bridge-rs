//! Optional uninstall step. The caller has already locked the current user's
//! default state. Never follow a path from settings, a receipt or an export.
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::Path,
};

fn state_file(name: &str) -> bool {
    matches!(
        name,
        "config.json"
            | "ui-preferences.json"
            | "engine.json"
            | "engine-startup.log"
            | "last-run.json"
            | "last-setup.json"
    ) || name
        .strip_prefix("setup-")
        .and_then(|s| s.strip_suffix(".json"))
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn capture_file(name: &str) -> bool {
    name.strip_prefix("capture-")
        .and_then(|s| s.strip_suffix(".jsonl"))
        .is_some_and(|s| s.parse::<u128>().is_ok_and(|n| n.to_string() == s))
}

// A timestamped name alone isn't sufficient to identify a user recording.
// Inspect only the first line, supporting legacy RawReport, v1 and v2.
fn is_recording(file: &File) -> io::Result<bool> {
    let mut first = Vec::new();
    BufReader::new(file.take(16_384)).read_until(b'\n', &mut first)?;
    let Ok(header) = serde_json::from_slice::<serde_json::Value>(&first) else {
        return Ok(false);
    };
    Ok(if header.get("event").is_none() {
        serde_json::from_value::<jc2_core::RawReport>(header).is_ok()
    } else {
        header["event"] == "start"
            && matches!(header["version"].as_u64(), Some(1..=3))
            && header["decoder"].is_string()
    })
}

fn refused() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "unsafe or linked personal data path",
    )
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::*;

    // The parent is already pinned. Reject a reparse point on the leaf
    // and exclude delete sharing so a checked leaf cannot move.
    fn open(path: &Path, directory: bool) -> io::Result<File> {
        let access = if directory {
            FILE_READ_ATTRIBUTES
        } else {
            FILE_GENERIC_READ | DELETE
        };
        let file = File::options()
            .access_mode(access)
            .share_mode(if directory {
                FILE_SHARE_READ | FILE_SHARE_WRITE
            } else {
                FILE_SHARE_READ
            })
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file and info remain live throughout the synchronous call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
            || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || (!directory && info.nNumberOfLinks != 1)
        {
            return Err(refused());
        }
        Ok(file)
    }

    pub(super) use crate::windows_privacy::pin_private_directory as pin;

    pub(super) fn pin_captures(path: &Path) -> io::Result<Option<File>> {
        // Open this child without following a junction. Do not adopt an
        // unrelated empty directory by creating a marker or resetting ACLs.
        let guard = open(path, true)?;
        if fs::read_dir(path)?.next().transpose()?.is_none() {
            return Ok(None);
        }
        crate::windows_privacy::ensure_private_directory(path)?;
        Ok(Some(guard))
    }

    pub(super) struct Target(pub File);

    impl Target {
        pub(super) fn checked(path: &Path) -> io::Result<Self> {
            open(path, false).map(Self)
        }
        pub(super) fn delete(self) -> io::Result<()> {
            let info = FILE_DISPOSITION_INFO { DeleteFile: true };
            // SAFETY: delete exactly the object inspected above. No second
            // name lookup. The owned handle is closed when self drops.
            let ok = unsafe {
                SetFileInformationByHandle(
                    self.0.as_raw_handle(),
                    FileDispositionInfo,
                    std::ptr::from_ref(&info).cast(),
                    size_of_val(&info) as u32,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub(super) fn pin(path: &Path) -> io::Result<File> {
        if !fs::symlink_metadata(path)?.is_dir() {
            return Err(refused());
        }
        File::open(path)
    }

    pub(super) fn pin_captures(path: &Path) -> io::Result<Option<File>> {
        pin(path).map(Some)
    }

    pub(super) struct Target(pub File, std::path::PathBuf);

    impl Target {
        pub(super) fn checked(path: &Path) -> io::Result<Self> {
            let meta = fs::symlink_metadata(path)?;
            if !meta.is_file() {
                return Err(refused());
            }
            #[cfg(unix)]
            if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
                return Err(refused());
            }
            Ok(Self(File::open(path)?, path.to_owned()))
        }

        pub(super) fn delete(self) -> io::Result<()> {
            fs::remove_file(self.1)
        }
    }
}

fn collect(dir: &Path, captures: bool, targets: &mut Vec<platform::Target>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let matches = if captures {
            capture_file(name)
        } else {
            state_file(name)
        };
        if matches {
            let target = platform::Target::checked(&entry.path())?;
            if !captures || is_recording(&target.0)? {
                targets.push(target);
            }
        }
    }
    Ok(())
}

pub(crate) fn remove_personal_data(state_dir: &Path) -> Result<(), String> {
    let cleanup = || -> io::Result<()> {
        let _state = platform::pin(state_dir)?;
        let mut targets = Vec::new();
        collect(state_dir, false, &mut targets)?;
        let captures = state_dir.join("captures");
        let guard = match fs::symlink_metadata(&captures) {
            Ok(_) => platform::pin_captures(&captures)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if guard.is_some() {
            collect(&captures, true, &mut targets)?;
        }
        for target in targets {
            target.delete()?;
        }
        Ok(())
    };
    cleanup().map_err(|e| format!("Could not remove Bridge settings and recordings: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::ensure_private_directory;

    const V2: &str = r#"{"event":"start","version":2,"decoder":"mock"}"#;
    const OLD: &str = r#"{"adapter_id":"a","controller_id":"c","side":"left","format":"raw_gatt","received_micros":0,"bytes":[]}"#;

    #[test]
    fn purge_only_default_settings_receipts_and_recognized_recordings() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        let captures = state.join("captures");
        ensure_private_directory(&state).unwrap();
        ensure_private_directory(&captures).unwrap();
        let remove = [
            "config.json",
            "ui-preferences.json",
            "engine.json",
            "engine-startup.log",
            "last-run.json",
            "last-setup.json",
            "setup-0123456789abcdef0123456789abcdef.json",
        ];
        for name in remove {
            fs::write(state.join(name), b"private").unwrap();
        }
        let keep = [
            "driver-ledger.json",
            "engine.lock",
            "setup-other.json",
            "notes.txt",
            "captures/export.jsonl",
            "captures/capture-backup.jsonl",
            "captures/capture-123.jsonl",
        ];
        for name in keep {
            fs::write(state.join(name), b"other").unwrap();
        }
        let v2 = captures.join("capture-1777777777777.jsonl");
        let legacy = captures.join("capture-1234.jsonl");
        fs::write(&v2, format!("{V2}\nmore\n")).unwrap();
        fs::write(&legacy, OLD).unwrap();
        for _ in 0..2 {
            remove_personal_data(&state).unwrap();
            assert!(!legacy.exists() && !v2.exists());
            assert!(remove.iter().all(|name| !state.join(name).exists()));
            for name in keep {
                assert_eq!(fs::read(state.join(name)).unwrap(), b"other");
            }
            ensure_private_directory(&state).unwrap();
            ensure_private_directory(&captures).unwrap();
        }
    }

    #[test]
    fn purge_refuses_links_before_changing_files() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        ensure_private_directory(&state).unwrap();
        let external = root.path().join("outside.txt");
        fs::write(&external, b"keep").unwrap();
        fs::write(state.join("config.json"), b"private").unwrap();
        fs::hard_link(&external, state.join("last-run.json")).unwrap();
        assert!(remove_personal_data(&state).is_err());
        assert_eq!(fs::read(&external).unwrap(), b"keep");
        assert!(state.join("config.json").is_file());
        fs::remove_file(state.join("last-run.json")).unwrap();
        remove_personal_data(&state).unwrap();
        assert!(!state.join("config.json").exists());
    }

    #[cfg(windows)]
    #[test]
    fn purge_refuses_unowned_capture_directory() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        ensure_private_directory(&state).unwrap();
        let captures = state.join("captures");
        fs::create_dir(&captures).unwrap();
        remove_personal_data(&state).unwrap();
        assert_eq!(fs::read_dir(&captures).unwrap().count(), 0);
        let external = captures.join("capture-123.jsonl");
        fs::write(&external, V2).unwrap();
        assert!(remove_personal_data(&state).is_err());
        assert_eq!(fs::read_to_string(&external).unwrap(), V2);
    }

    #[cfg(unix)]
    #[test]
    fn purge_never_descends_through_a_link() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        ensure_private_directory(&state).unwrap();
        let external = root.path().join("capture-123.jsonl");
        fs::write(&external, V2).unwrap();
        std::os::unix::fs::symlink(root.path(), state.join("captures")).unwrap();
        assert!(remove_personal_data(&state).is_err());
        assert_eq!(fs::read_to_string(&external).unwrap(), V2);
    }
}
