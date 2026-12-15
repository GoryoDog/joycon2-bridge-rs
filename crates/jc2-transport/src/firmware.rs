//! Normal Realtek epatch container loading, not controller firmware modification.
//!
//! Format provenance: Google Bumble `bumble/drivers/rtk.py` (Apache-2.0),
//! blob 24bb78b3a911ebcd7d8474bef79ce605b029f035. The loader selects the
//! vendor-provided ROM variant and fills the version field required by its normal
//! download format. Supplied binary files are never rewritten on disk.
//! Fragment numbering follows Linux `drivers/bluetooth/btrtl.c`.
//!
//! Referenced/adapted format code: Copyright 2021-2023 Google LLC, licensed under
//! Apache-2.0. This port adds strict range checks and restricts loading to the
//! established RTL8761BU profile. See LICENSE-BUMBLE-APACHE and NOTICE in this crate.

use std::path::Path;

use crate::TransportError;

const HEADER_LEN: usize = 14;
const TRAILER: [u8; 4] = [0x51, 0x04, 0xfd, 0x77];
pub(crate) const FRAGMENT_LEN: usize = 252;
const MAX_FIRMWARE_SIZE: u64 = 4 * 1024 * 1024;
const MAX_CONFIG_SIZE: u64 = 64 * 1024;

pub(crate) struct FirmwareImage {
    pub version: u32,
    pub payload: Vec<u8>,
}

fn invalid(message: &str) -> TransportError {
    TransportError::Firmware(message.into())
}

fn u16_at(data: &[u8], offset: usize) -> Result<u16, TransportError> {
    let bytes = data
        .get(offset..offset + 2)
        .ok_or_else(|| invalid("truncated epatch table"))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(data: &[u8], offset: usize) -> Result<u32, TransportError> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or_else(|| invalid("truncated epatch table"))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

pub(crate) fn parse_epatch(
    data: &[u8],
    rom_version: u8,
    config: &[u8],
) -> Result<FirmwareImage, TransportError> {
    if data.len() < HEADER_LEN + 7 || !data.starts_with(b"Realtech") || !data.ends_with(&TRAILER) {
        return Err(invalid("not a supported Realtek epatch container"));
    }
    let mut offset = data.len() - TRAILER.len();
    let mut project = None;
    while offset >= HEADER_LEN + 2 {
        let length = usize::from(data[offset - 2]);
        let opcode = data[offset - 1];
        offset -= 2;
        if opcode == 0xff {
            break;
        }
        if length == 0 || length > offset.saturating_sub(HEADER_LEN) {
            return Err(invalid("invalid epatch extension length"));
        }
        if opcode == 0 && length == 1 {
            project = Some(data[offset - 1]);
            break;
        }
        offset -= length;
    }
    if project != Some(14) {
        return Err(invalid(
            "firmware project does not match RTL8761BU; expected project 14",
        ));
    }
    let version = u32_at(data, 8)?;
    let count = usize::from(u16_at(data, 12)?);
    let table_end = HEADER_LEN
        .checked_add(
            count
                .checked_mul(8)
                .ok_or_else(|| invalid("epatch table overflow"))?,
        )
        .ok_or_else(|| invalid("epatch table overflow"))?;
    if count == 0 || table_end > offset.saturating_sub(1) {
        return Err(invalid(
            "epatch table extends outside the firmware container",
        ));
    }
    let wanted = u16::from(rom_version) + 1;
    let mut selected = None;
    for index in 0..count {
        let chip = u16_at(data, HEADER_LEN + index * 2)?;
        let length = usize::from(u16_at(data, HEADER_LEN + count * 2 + index * 2)?);
        let start = u32_at(data, HEADER_LEN + count * 4 + index * 4)? as usize;
        let end = start
            .checked_add(length)
            .ok_or_else(|| invalid("epatch segment overflow"))?;
        if start < table_end || length < 4 || end > offset.saturating_sub(1) {
            return Err(invalid("epatch segment lies outside the firmware data"));
        }
        if chip == wanted {
            if selected.is_some() {
                return Err(invalid("duplicate epatch ROM variant"));
            }
            let mut payload = data[start..end - 4].to_vec();
            payload.extend_from_slice(&version.to_le_bytes());
            payload.extend_from_slice(config);
            selected = Some(payload);
        }
    }
    Ok(FirmwareImage {
        version,
        payload: selected
            .ok_or_else(|| invalid("vendor firmware has no variant for this ROM version"))?,
    })
}

fn read_bounded(path: &Path, maximum: u64) -> Result<Vec<u8>, TransportError> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|error| {
        invalid(&format!(
            "cannot read {}: {error}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ))
    })?;
    if file
        .metadata()
        .map_err(|error| invalid(&error.to_string()))?
        .len()
        > maximum
    {
        return Err(invalid("vendor firmware file exceeds its size limit"));
    }
    let mut bytes = Vec::new();
    file.take(maximum + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| invalid(&error.to_string()))?;
    if bytes.len() as u64 > maximum {
        return Err(invalid("vendor firmware file exceeds its size limit"));
    }
    Ok(bytes)
}

pub(crate) fn load(directory: &Path, rom_version: u8) -> Result<FirmwareImage, TransportError> {
    let data = read_bounded(&directory.join("rtl8761bu_fw.bin"), MAX_FIRMWARE_SIZE)?;
    let config_path = directory.join("rtl8761bu_config.bin");
    let config = if config_path.exists() {
        read_bounded(&config_path, MAX_CONFIG_SIZE)?
    } else {
        Vec::new()
    };
    validate_config(&config)?;
    parse_epatch(&data, rom_version, &config)
}

fn validate_config(config: &[u8]) -> Result<(), TransportError> {
    // RTL8761BU's normal loader permits absent configuration, unlike several other
    // Realtek families. If present it must be a complete vendor config container.
    if config.is_empty() {
        return Ok(());
    }
    if config.len() < 6 || config[..4] != [0x55, 0xab, 0x23, 0x87] {
        return Err(invalid("invalid Realtek vendor configuration header"));
    }
    if usize::from(u16::from_le_bytes([config[4], config[5]])) != config.len() - 6 {
        return Err(invalid("Realtek vendor configuration length mismatch"));
    }
    let mut cursor = 6;
    while cursor < config.len() {
        if config.len() - cursor < 3 {
            return Err(invalid("truncated Realtek vendor configuration entry"));
        }
        cursor += 3 + usize::from(config[cursor + 2]);
        if cursor > config.len() {
            return Err(invalid(
                "Realtek vendor configuration entry exceeds the container",
            ));
        }
    }
    Ok(())
}

/// The final command is present even for an exact multiple of 252 bytes. Index
/// zero is used only for the first fragment; later wraps restart at one.
pub(crate) fn fragments(payload: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    let count = payload.len() / FRAGMENT_LEN + 1;
    (0..count).map(move |index| {
        let ordinal = if index == 0 {
            0
        } else {
            ((index - 1) % 127 + 1) as u8
        };
        let final_fragment = index + 1 == count;
        let mut fragment = vec![ordinal | if final_fragment { 0x80 } else { 0 }];
        let start = index * FRAGMENT_LEN;
        let end = (start + FRAGMENT_LEN).min(payload.len());
        fragment.extend_from_slice(&payload[start..end]);
        fragment
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_container() -> Vec<u8> {
        let mut data = b"Realtech".to_vec();
        data.extend_from_slice(&0x1234_5678_u32.to_le_bytes());
        data.extend_from_slice(&1_u16.to_le_bytes());
        data.extend_from_slice(&2_u16.to_le_bytes()); // ROM version one
        data.extend_from_slice(&8_u16.to_le_bytes());
        data.extend_from_slice(&22_u32.to_le_bytes());
        data.extend_from_slice(&[0x10, 0x20, 0x30, 0x40, 0, 0, 0, 0]);
        data.extend_from_slice(&[14, 1, 0]);
        data.extend_from_slice(&TRAILER);
        data
    }

    #[test]
    fn selects_matching_vendor_rom_variant_and_normal_version_trailer() {
        let image = parse_epatch(&synthetic_container(), 1, &[0xaa, 0xbb]).unwrap();
        assert_eq!(image.version, 0x1234_5678);
        assert_eq!(
            image.payload,
            [0x10, 0x20, 0x30, 0x40, 0x78, 0x56, 0x34, 0x12, 0xaa, 0xbb]
        );
        assert!(parse_epatch(&synthetic_container(), 0, &[]).is_err());
    }

    #[test]
    fn rejects_malformed_firmware_before_any_download() {
        let original = synthetic_container();
        for length in 0..original.len() {
            assert!(parse_epatch(&original[..length], 1, &[]).is_err());
        }
        let mut wrong_project = original.clone();
        wrong_project[30] = 3;
        assert!(parse_epatch(&wrong_project, 1, &[]).is_err());
        let mut invalid_offset = original;
        invalid_offset[18..22].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_epatch(&invalid_offset, 1, &[]).is_err());
    }

    #[test]
    fn transfer_ends_exact_multiples_and_wraps_without_reusing_zero() {
        let payload = vec![0x42; FRAGMENT_LEN * 128];
        let packets: Vec<_> = fragments(&payload).collect();
        assert_eq!(packets.len(), 129);
        assert_eq!(packets[0][0], 0);
        assert_eq!(packets[127][0], 127);
        assert_eq!(packets[128], [0x81]);
        let small = vec![0x33; 253];
        let packets: Vec<_> = fragments(&small).collect();
        assert_eq!(packets[1], [0x81, 0x33]);
    }

    #[test]
    fn vendor_configuration_entries_must_fit_the_declared_container() {
        assert!(validate_config(&[]).is_ok());
        assert!(validate_config(&[0x55, 0xab, 0x23, 0x87, 4, 0, 0x0c, 0, 1, 0xaa]).is_ok());
        assert!(validate_config(&[0x55, 0xab, 0x23, 0x87, 4, 0, 0x0c, 0, 2, 0xaa]).is_err());
        assert!(validate_config(&[0x55, 0xab, 0x23, 0x87, 2, 0, 0x0c, 0]).is_err());
    }
}

#[test]
fn distributed_firmware_supports_both_packaged_rom_variants() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/firmware");
    for rom in [0, 1] {
        let image = load(&dir, rom).unwrap();
        assert_eq!(image.version, 0xdfc6d922);
        assert!(!image.payload.is_empty());
    }
    assert!(load(&dir, 2).is_err());
}
