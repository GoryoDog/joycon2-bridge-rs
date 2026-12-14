//! usbip-win2 v0.9.8.1 ABI and explicit attachment ownership.
//!
//! ABI reference: vadimgrn/usbip-win2, tag v.0.9.8.1,
//! include/usbip/vhci.h. No first-interface fallback or all-port detach exists here.
use crate::{OutputError, Result};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

pub const DRIVER_VERSION: &str = "0.9.8.1";
pub const HARDWARE_ID: &str = r"ROOT\USBIP_WIN2\UDE";
pub const UDE_SERVICE: &str = "usbip2_ude";
pub const FILTER_SERVICE: &str = "JoyCon2BridgeUsbipFilter";
pub const IOCTL_PLUGIN_ONCE: u32 = 0x22e018;
pub const IOCTL_PLUGOUT: u32 = 0x22e004;
pub const IOCTL_GET_IMPORTED: u32 = 0x22e008;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub controller_instance_id: String,
    pub bus_id: String,
    pub port: i32,
    pub location_hash: u32,
}

/// Implementations must attach to one explicitly selected controller and detach
/// only the exact successful attachment returned by that controller.
pub trait UsbIpAttacher: Send {
    fn attach(&mut self, endpoint: SocketAddr, bus_id: &str) -> Result<Attachment>;
    fn detach(&mut self, attachment: &Attachment) -> Result<()>;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct DeviceLocation {
    pub port: i32,
    pub location_hash: u32,
    pub bus_id: [u8; 32],
    pub service: [u8; 32],
    pub host: [u8; 1025],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PluginRequest {
    pub size: u32,
    pub location: DeviceLocation,
    pub serial: [u8; 16],
    pub wsk_events: u8,
}

impl PluginRequest {
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub(crate) fn new(endpoint: SocketAddr, bus_id: &str) -> Result<Self> {
        if !endpoint.ip().is_loopback() || endpoint.port() == 0 {
            return Err(OutputError::InvalidConfig(
                "USBIP requires a nonzero loopback endpoint".into(),
            ));
        }
        if bus_id.len() >= 32
            || bus_id.is_empty()
            || !bus_id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        {
            return Err(OutputError::InvalidConfig(
                "invalid VIIPER USB bus identifier".into(),
            ));
        }
        let mut value = Self {
            size: size_of::<Self>() as u32,
            location: DeviceLocation {
                port: 0,
                location_hash: 0,
                bus_id: [0; 32],
                service: [0; 32],
                host: [0; 1025],
            },
            serial: [0; 16],
            wsk_events: 0,
        };
        value.location.bus_id[..bus_id.len()].copy_from_slice(bus_id.as_bytes());
        let service = endpoint.port().to_string();
        value.location.service[..service.len()].copy_from_slice(service.as_bytes());
        let host = endpoint.ip().to_string();
        value.location.host[..host.len()].copy_from_slice(host.as_bytes());
        Ok(value)
    }

    #[cfg(windows)]
    pub(crate) fn wire_bytes(&self) -> Vec<u8> {
        // Serialize fields explicitly so ABI padding never contains stack bytes.
        let mut data = vec![0; 1124];
        data[..4].copy_from_slice(&self.size.to_le_bytes());
        data[12..44].copy_from_slice(&self.location.bus_id);
        data[44..76].copy_from_slice(&self.location.service);
        data[76..1101].copy_from_slice(&self.location.host);
        data[1104..1120].copy_from_slice(&self.serial);
        data[1120] = self.wsk_events;
        data
    }
}

const _: () = assert!(size_of::<DeviceLocation>() == 1100);
const _: () = assert!(size_of::<PluginRequest>() == 1124);
const _: () = assert!(std::mem::offset_of!(PluginRequest, serial) == 1104);

#[cfg(any(windows, test))]
pub(crate) const IMPORTED_ROW_SIZE: usize = 1132;

#[cfg(any(windows, test))]
pub(crate) struct ImportedLocation {
    pub port: i32,
    pub location_hash: u32,
    pub bus_id: String,
    pub service: String,
    pub host: String,
}

#[cfg(any(windows, test))]
pub(crate) fn import_inventory_buffer() -> Vec<u8> {
    let mut buffer = vec![0; 4 + 255 * IMPORTED_ROW_SIZE];
    // vhci_ioctl.cpp checks sizeof(get_imported_devices), whose ANYSIZE_ARRAY
    // contains ONE record. This field is not the allocation's full capacity.
    buffer[..4].copy_from_slice(&(4u32 + IMPORTED_ROW_SIZE as u32).to_le_bytes());
    buffer
}

#[cfg(any(windows, test))]
pub(crate) fn plugin_port(response: &[u8]) -> Result<i32> {
    if response.len() < 8 {
        return Err(OutputError::Protocol(
            "truncated USBIP attachment result".into(),
        ));
    }
    // The upstream request completes with information = offsetof(port)+4 = 8.
    // location_hash is therefore obtained separately from the import inventory.
    let port = i32::from_le_bytes(response[4..8].try_into().expect("checked slice"));
    if port <= 0 {
        return Err(OutputError::Protocol(
            "invalid USBIP attachment port".into(),
        ));
    }
    Ok(port)
}

#[cfg(any(windows, test))]
pub(crate) fn parse_imported_locations(response: &[u8]) -> Result<Vec<ImportedLocation>> {
    if response.len() < 4 || !(response.len() - 4).is_multiple_of(IMPORTED_ROW_SIZE) {
        return Err(OutputError::Protocol(
            "invalid USBIP inventory response size".into(),
        ));
    }
    fn field(bytes: &[u8]) -> Result<String> {
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .ok_or_else(|| OutputError::Protocol("unterminated USBIP location".into()))?;
        String::from_utf8(bytes[..end].to_vec())
            .map_err(|_| OutputError::Protocol("invalid USBIP location encoding".into()))
    }
    response[4..]
        .as_chunks::<IMPORTED_ROW_SIZE>()
        .0
        .iter()
        .map(|row| {
            Ok(ImportedLocation {
                port: i32::from_le_bytes(row[..4].try_into().expect("fixed ABI slice")),
                location_hash: u32::from_le_bytes(row[4..8].try_into().expect("fixed ABI slice")),
                bus_id: field(&row[8..40])?,
                service: field(&row[40..72])?,
                host: field(&row[72..1097])?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_abi_has_correct_offsets_and_rejects_remote_hosts() {
        assert_eq!(std::mem::offset_of!(DeviceLocation, bus_id), 8);
        assert_eq!(std::mem::offset_of!(DeviceLocation, host), 72);
        assert!(PluginRequest::new("192.0.2.4:3241".parse().unwrap(), "1-2").is_err());
        let request = PluginRequest::new("127.0.0.1:3241".parse().unwrap(), "1-2").unwrap();
        assert_eq!(&request.location.bus_id[..4], b"1-2\0");
        assert_eq!(&request.location.service[..5], b"3241\0");
        assert_eq!(request.size, 1124);
    }

    #[test]
    fn import_inventory_uses_single_row_size_and_attach_returns_only_port() {
        let buffer = import_inventory_buffer();
        assert_eq!(&buffer[..4], &1136u32.to_le_bytes());
        assert_eq!(buffer.len(), 4 + 255 * 1132);
        assert_eq!(plugin_port(&[0x64, 0x04, 0, 0, 9, 0, 0, 0]).unwrap(), 9);
        assert!(plugin_port(&[0; 7]).is_err());
        assert!(plugin_port(&[0; 8]).is_err());
        let mut response = vec![0; 1136];
        response[..4].copy_from_slice(&1136u32.to_le_bytes());
        response[4..8].copy_from_slice(&9i32.to_le_bytes());
        response[8..12].copy_from_slice(&0xaabbccddu32.to_le_bytes());
        response[12..16].copy_from_slice(b"7-1\0");
        response[44..49].copy_from_slice(b"3241\0");
        response[76..86].copy_from_slice(b"127.0.0.1\0");
        let records = parse_imported_locations(&response).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].port, 9);
        assert_eq!(records[0].location_hash, 0xaabbccdd);
        assert_eq!(
            (&*records[0].bus_id, &*records[0].service, &*records[0].host),
            ("7-1", "3241", "127.0.0.1")
        );
        assert!(parse_imported_locations(&response[..1135]).is_err());
        assert!(parse_imported_locations(&response[..4]).unwrap().is_empty());
    }
}
