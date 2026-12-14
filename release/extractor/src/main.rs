//! Build tool: parse a fixed public Inno archive without executing any setup code.
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, error::Error, fs, path::Path};

const INSTALLER_SHA256: &str = "38cad6d4432b52d5bb9409d9ad03b72fdffc4ada4cd3a48fbeca1a2752a8518a";
const INSTALLER_SIZE: usize = 26_083_632;
const FILES: [&str; 4] = [
    "usbip2_ude.inf",
    "usbip2_ude.sys",
    "usbip2_ude.cat",
    "usbip2_filter.sys",
];

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err("usage: jc2-driver-extractor PINNED-INSTALLER NEW-OUTPUT-DIRECTORY".into());
    }
    extract(Path::new(&args[0]), Path::new(&args[1]))
}

fn is_pinned_installer(bytes: &[u8]) -> bool {
    if bytes.len() != INSTALLER_SIZE {
        return false;
    }
    let expected = INSTALLER_SHA256.as_bytes();
    let digits = b"0123456789abcdef";
    Sha256::digest(bytes)
        .iter()
        .enumerate()
        .all(|(index, byte)| {
            digits[(byte >> 4) as usize] == expected[index * 2]
                && digits[(byte & 0xf) as usize] == expected[index * 2 + 1]
        })
}

fn allowed_destination(destination: &str) -> Option<&'static str> {
    FILES
        .into_iter()
        .find(|name| destination == format!("{{tmp}}\\{name}"))
}

fn extract(installer: &Path, output: &Path) -> Result<(), Box<dyn Error>> {
    let metadata = fs::symlink_metadata(installer)?;
    if !metadata.is_file() || metadata.len() != INSTALLER_SIZE as u64 {
        return Err("installer must be the pinned ordinary file of the expected size".into());
    }
    let bytes = fs::read(installer)?;
    if !is_pinned_installer(&bytes) {
        return Err("installer SHA-256 differs from the pinned upstream asset".into());
    }
    let parsed = innospect::InnoInstaller::from_bytes(&bytes)?;
    let mut selected = BTreeMap::new();
    for entry in parsed.files() {
        let Some(name) = allowed_destination(&entry.destination) else {
            continue;
        };
        if selected.contains_key(name) {
            return Err(format!("duplicate allowed archive entry: {name}").into());
        }
        let contents = parsed.extract_to_vec(entry)?;
        if contents.is_empty() || contents.len() > 1_048_576 {
            return Err(format!("unexpected driver file length: {name}").into());
        }
        selected.insert(name, contents);
    }
    if selected.len() != FILES.len() {
        return Err("archive does not contain exactly the four permitted driver entries".into());
    }
    // Do not overwrite an existing directory or interpret destinations from the archive.
    fs::create_dir(output)?;
    for (name, contents) in selected {
        fs::write(output.join(name), contents)?;
        println!("extracted {name}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_the_global_filter_inf_and_non_tmp_entries() {
        assert_eq!(
            allowed_destination("{tmp}\\usbip2_ude.inf"),
            Some("usbip2_ude.inf")
        );
        assert_eq!(
            allowed_destination("{tmp}\\usbip2_filter.sys"),
            Some("usbip2_filter.sys")
        );
        for excluded in [
            "{tmp}\\usbip2_filter.inf",
            "{app}\\usbip2_ude.inf",
            "{tmp}\\..\\usbip2_ude.inf",
            "{tmp}\\nested\\usbip2_ude.inf",
            "{tmp}\\USBIP2_UDE.INF",
            "usbip2_ude.inf",
        ] {
            assert_eq!(allowed_destination(excluded), None, "{excluded}");
        }
    }

    #[test]
    fn rejects_wrong_size_or_wrong_content_before_archive_parsing() {
        assert!(!is_pinned_installer(b"MZ-not-the-installer"));
        assert!(!is_pinned_installer(&vec![0; INSTALLER_SIZE]));
    }
}
