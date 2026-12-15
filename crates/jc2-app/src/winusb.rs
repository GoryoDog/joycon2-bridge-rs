//! Per-instance UB500 driver transitions for the explicit, elevated setup command.
//! Discovery is the normal transport inventory. Never accept an index, hardware
//! ID alone, interface child, arbitrary path or a caller-supplied driver package.

#[cfg(windows)]
mod windows;

const UB500: &str = r"USB\VID_2357&PID_0604";
#[cfg(any(windows, test))]
const BT_RADIO: &str = r"USB\Class_E0&SubClass_01&Prot_01";

fn instance_id(adapter: &str) -> Result<&str, String> {
    let bad = "Select one exact UB500 instance from the adapter inventory.";
    let id = adapter.strip_prefix("usb:2357:0604:").ok_or(bad)?;
    let (hardware, suffix) = id.rsplit_once('\\').ok_or(bad)?;
    if !hardware.eq_ignore_ascii_case(UB500)
        || id.len() >= 200
        || suffix.is_empty()
        || !suffix
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"&._-".contains(&c))
    {
        return Err(bad.into());
    }
    Ok(id)
}

pub(crate) fn apply(adapter_id: &str, restore: bool) -> Result<(String, bool), String> {
    let id = instance_id(adapter_id)?;
    #[cfg(windows)]
    {
        change(&windows::SetupApi, id, restore)
    }
    #[cfg(not(windows))]
    {
        let _ = (id, restore);
        Err("UB500 driver changes require Windows.".into())
    }
}

#[cfg(any(windows, test))]
use policy::*;

#[cfg(any(windows, test))]
mod policy {
    use super::{BT_RADIO, UB500};

    #[derive(Clone, Copy)]
    pub(super) struct Driver {
        pub service: &'static str,
        pub inf: &'static str,
        pub model: &'static str,
    }

    pub(super) const WINUSB: Driver = Driver {
        service: "WinUSB",
        inf: "winusb.inf",
        model: r"USB\MS_COMP_WINUSB",
    };
    pub(super) const BLUETOOTH: Driver = Driver {
        service: "BTHUSB",
        inf: "bth.inf",
        model: BT_RADIO,
    };

    #[derive(Clone)]
    pub(super) struct State {
        pub instance: String,
        pub hardware_ids: String,
        pub compatible_ids: String,
        pub service: String,
        pub inf: String,
        pub started: bool,
    }

    impl State {
        pub fn verify(&self, id: &str, driver: Driver) -> Result<(), String> {
            let has = |list: &str, value| list.split('\0').any(|s| s.eq_ignore_ascii_case(value));
            if !self.instance.eq_ignore_ascii_case(id)
                || !has(&self.hardware_ids, UB500)
                || !has(&self.compatible_ids, BT_RADIO)
            {
                return Err("The selected UB500 radio changed or is not present.".into());
            }
            if !driver.service.eq_ignore_ascii_case(&self.service)
                || !driver.inf.eq_ignore_ascii_case(&self.inf)
            {
                return Err(format!(
                    "Expected Windows {} ({}), found {} ({}). Refresh the inventory. OEM drivers are not replaced.",
                    driver.service, driver.inf, self.service, self.inf
                ));
            }
            Ok(())
        }
    }

    pub(super) trait Backend {
        fn read(&self, id: &str) -> Result<State, String>;
        fn install(&self, id: &str, from: Driver, to: Driver) -> Result<bool, String>;
        fn pause(&self);
    }

    pub(super) fn change(
        api: &impl Backend,
        id: &str,
        restore: bool,
    ) -> Result<(String, bool), String> {
        let (from, to) = if restore {
            (WINUSB, BLUETOOTH)
        } else {
            (BLUETOOTH, WINUSB)
        };
        api.read(id)?.verify(id, from)?;
        if api.install(id, from, to)? {
            return Ok((
                format!(
                    "Restart Windows to finish installing {} on the selected UB500, then refresh.",
                    to.service
                ),
                true,
            ));
        }
        // PnP can briefly remove the instance or expose its previous driver.
        // Re-open exactly that ID and never retry the mutation.
        for _ in 0..25 {
            if let Ok(state) = api.read(id)
                && state.verify(id, to).is_ok()
                && state.started
            {
                return Ok((
                    format!("{} started on the selected UB500.", to.service),
                    false,
                ));
            }
            api.pause();
        }
        Err(format!(
            "Windows accepted the change but {} has not started on the selected UB500. Refresh and check Device Manager before retrying or restoring Bluetooth.",
            to.service
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const FIRST: &str = r"usb\vid_2357&pid_0604\6&0123abc&0&1";
    const SECOND: &str = r"usb\vid_2357&pid_0604\6&0123abc&0&2";

    struct Mock {
        state: RefCell<State>,
        install_result: Result<bool, String>,
        calls: RefCell<Vec<(String, &'static str)>>,
        started: bool,
    }

    impl Default for Mock {
        fn default() -> Self {
            Self {
                state: RefCell::new(State {
                    instance: FIRST.to_ascii_uppercase(),
                    hardware_ids: "USB\\VID_2357&PID_0604&REV_0200\0USB\\VID_2357&PID_0604\0\0"
                        .into(),
                    compatible_ids: "USB\\Class_E0&SubClass_01&Prot_01\0USB\\Class_E0\0\0".into(),
                    service: "BTHUSB".into(),
                    inf: "bth.inf".into(),
                    started: false, // Windows may have parked the second radio.
                }),
                install_result: Ok(false),
                calls: RefCell::default(),
                started: true,
            }
        }
    }

    impl Backend for Mock {
        fn read(&self, _: &str) -> Result<State, String> {
            Ok(self.state.borrow().clone())
        }
        fn install(&self, id: &str, _: Driver, to: Driver) -> Result<bool, String> {
            self.calls.borrow_mut().push((id.into(), to.model));
            if self.install_result == Ok(false) {
                let mut s = self.state.borrow_mut();
                s.service = to.service.into();
                s.inf = to.inf.into();
                s.started = self.started;
            }
            self.install_result.clone()
        }
        fn pause(&self) {}
    }

    #[test]
    fn only_the_selected_inbox_ub500_can_change_driver() {
        for malformed in [
            FIRST,
            r"usb:2357:0604:usb\vid_2357&pid_0604\",
            r"usb:2357:0604:usb\vid_2357&pid_0604&mi_00\1",
            r"usb:2357:0604:usb\vid_046d&pid_c24a\1",
            r"usb:2357:0604:usb\vid_2357&pid_0604\*",
            r"usb:2357:0604:usb\vid_2357&pid_0604\1\2",
            "usb:2357:0604:usb\\vid_2357&pid_0604\\1\0",
        ] {
            assert!(instance_id(malformed).is_err());
        }
        let mock = Mock::default();
        let adapter = format!("usb:2357:0604:{FIRST}");
        let id = instance_id(&adapter).unwrap();
        assert!(!change(&mock, id, false).unwrap().1);
        assert!(change(&mock, id, false).is_err());
        assert!(!change(&mock, id, true).unwrap().1);
        assert_eq!(
            *mock.calls.borrow(),
            [
                (FIRST.into(), r"USB\MS_COMP_WINUSB"),
                (FIRST.into(), BT_RADIO)
            ]
        );
        mock.state.borrow_mut().inf = "oem42.inf".into();
        assert!(change(&mock, id, false).is_err());
        mock.state.borrow_mut().service = "WinUSB".into();
        assert!(change(&mock, id, true).is_err());
        assert_eq!(mock.calls.borrow().len(), 2);
    }

    #[test]
    fn distinct_dongles_are_never_substituted() {
        let mock = Mock::default();
        assert!(change(&mock, SECOND, false).is_err());
        mock.state.borrow_mut().compatible_ids = "USB\\Class_03".into();
        assert!(change(&mock, FIRST, false).is_err());
        mock.state.borrow_mut().compatible_ids = BT_RADIO.into();
        mock.state.borrow_mut().hardware_ids = format!("{UB500}1");
        assert!(change(&mock, FIRST, false).is_err());
        assert!(mock.calls.borrow().is_empty());
    }

    #[test]
    fn failed_or_pending_installs_never_claim_a_started_device() {
        let mut mock = Mock {
            install_result: Err("policy blocked".into()),
            ..Default::default()
        };
        assert_eq!(change(&mock, FIRST, false).unwrap_err(), "policy blocked");
        mock.install_result = Ok(true);
        assert!(change(&mock, FIRST, false).unwrap().1);
        mock.install_result = Ok(false);
        mock.started = false;
        assert!(change(&mock, FIRST, false).is_err());
        assert_eq!(mock.calls.borrow().len(), 3);
    }
}
