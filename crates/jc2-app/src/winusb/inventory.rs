//! Setup is keyed by the same exact ID as transport, even for a parked second radio.
use jc2_core::AdapterId;
use jc2_transport::{AdapterInfo, WindowsAdapterStatus};

pub(super) struct Radio {
    pub id: String,
    pub location: String,
    pub service: Option<String>,
    pub inf: Option<String>,
    pub started: bool,
    pub problem: Option<u32>,
    pub blocked: Option<String>,
}

#[cfg(windows)]
pub(crate) fn enumerate(
    transport: Result<Vec<AdapterInfo>, String>,
) -> Result<Vec<AdapterInfo>, String> {
    let radios = super::windows::present_radios()?;
    match transport {
        Ok(devices) => Ok(inventory(radios, &devices)),
        Err(error) if radios.is_empty() => Err(error),
        Err(_) => Ok(inventory(radios, &[])),
    }
}

fn inventory(radios: Vec<Radio>, devices: &[AdapterInfo]) -> Vec<AdapterInfo> {
    // PnP is the authority for presence. Never match by order, port, or VID/PID alone.
    let mut result = Vec::new();
    for radio in radios {
        if super::instance_id(&radio.id).is_err() {
            continue;
        }
        let mut matches = devices
            .iter()
            .filter(|a| a.id.0.eq_ignore_ascii_case(&radio.id));
        let usb = matches.next();
        let ambiguous = matches.next().is_some();
        let visible = !ambiguous
            && usb.is_some_and(|a| {
                a.driver
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("winusb"))
            });
        let mut info = usb.cloned().unwrap_or(AdapterInfo {
            id: AdapterId(radio.id),
            vendor_id: 0x2357,
            product_id: 0x0604,
            manufacturer: None,
            product: None,
            serial_number: None,
            location: radio.location,
            driver: None,
            windows: None,
        });
        info.driver = radio.service;
        info.windows = Some(WindowsAdapterStatus {
            problem_code: radio.problem,
            started: radio.started,
            transport_visible: visible,
            driver_inf: radio.inf,
            setup_blocked: if ambiguous {
                Some("Duplicate USB identity. Refresh adapters.".into())
            } else {
                radio.blocked
            },
        });
        result.push(info);
    }
    result.sort_by(|a, b| a.id.0.cmp(&b.id.0));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn radio(suffix: &str) -> Radio {
        Radio {
            id: format!(r"usb:2357:0604:usb\vid_2357&pid_0604\{suffix}"),
            location: format!("Port {suffix}"),
            service: Some("BTHUSB".into()),
            inf: Some("bth.inf".into()),
            started: false,
            problem: Some(10),
            blocked: None,
        }
    }

    #[test]
    fn present_parked_radio_survives_missing_interface_and_reordered_inventory() {
        let mut working = radio("1");
        working.service = Some("WinUSB".into());
        working.inf = Some("winusb.inf".into());
        working.started = true;
        working.problem = None;
        let mut devices = inventory(vec![radio("3"), radio("1")], &[]);
        devices[0].driver = Some("WinUSB".into());
        devices[0].location = "hub:[1]".into();
        let list = inventory(vec![radio("2"), working, radio("bad\\child")], &devices);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].location, "hub:[1]");
        assert!(list[0].windows.as_ref().unwrap().transport_visible);
        assert_eq!(list[1].id.0, radio("2").id);
        assert_eq!(list[1].driver.as_deref(), Some("BTHUSB"));
        let status = list[1].windows.as_ref().unwrap();
        assert_eq!(status.problem_code, Some(10));
        assert!(!status.started && !status.transport_visible && status.setup_blocked.is_none());
        let dup = inventory(vec![radio("1")], &[devices[0].clone(), devices[0].clone()]);
        assert!(dup[0].windows.as_ref().unwrap().setup_blocked.is_some());
    }
}
