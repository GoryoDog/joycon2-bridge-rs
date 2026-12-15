//! Per-instance UB500 driver transitions for the explicit, elevated setup command.
//! Setup includes present radios without a working USB interface. Never accept an index, hardware
//! ID alone, interface child, arbitrary path or a caller-supplied driver package.

#[cfg(any(windows, test))]
pub(crate) mod inventory;
#[cfg(windows)]
mod registry;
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

pub(crate) fn apply(
    adapter_id: &str,
    restore: bool,
    expected_inf: Option<&str>,
) -> Result<(String, bool), String> {
    let id = instance_id(adapter_id)?;
    #[cfg(windows)]
    {
        let _exclusive = registry::Exclusive::acquire()?;
        change_checked(&windows::SetupApi, id, restore, expected_inf)
    }
    #[cfg(not(windows))]
    {
        let _ = (id, restore, expected_inf);
        Err("UB500 driver changes require Windows.".into())
    }
}

#[cfg(windows)]
pub(crate) fn restore_managed() -> Result<bool, String> {
    let _exclusive = registry::Exclusive::acquire()?;
    restore_all(&windows::SetupApi)
}

#[cfg(any(windows, test))]
use policy::*;

#[cfg(any(windows, test))]
mod policy {
    use super::{BT_RADIO, UB500};

    #[derive(Clone, Copy)]
    pub(super) struct Driver<'a> {
        pub service: &'static str,
        pub inf: &'a str,
        pub digest: Option<&'a [u8; 32]>,
        pub model: &'a str,
    }

    pub(super) const WINUSB: Driver<'static> = Driver {
        digest: None,
        service: "WinUSB",
        inf: "winusb.inf",
        model: r"USB\MS_COMP_WINUSB",
    };
    pub(super) const BLUETOOTH: Driver<'static> = Driver {
        digest: None,
        service: "BTHUSB",
        inf: "bth.inf",
        model: BT_RADIO,
    };

    #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(super) struct Oem {
        pub inf: String,
        pub model: String,
        pub digest: [u8; 32],
    }

    impl Oem {
        pub fn validate(&self) -> Result<(), String> {
            let digits = self
                .inf
                .strip_prefix("oem")
                .and_then(|s| s.strip_suffix(".inf"))
                .unwrap_or("");
            let model = self.model.to_ascii_uppercase();
            if digits.is_empty()
                || digits.len() > 10
                || !digits.bytes().all(|b| b.is_ascii_digit())
                || !(model == UB500
                    || model
                        .strip_prefix(UB500)
                        .and_then(|s| s.strip_prefix("&REV_"))
                        .is_some_and(|rev| {
                            rev.len() == 4 && rev.bytes().all(|b| b.is_ascii_hexdigit())
                        }))
            {
                return Err(
                    "Expected a Windows OEM INF for this exact UB500 hardware model.".into(),
                );
            }
            Ok(())
        }
    }

    pub(super) fn bluetooth(origin: Option<&Oem>) -> Result<Driver<'_>, String> {
        match origin {
            None => Ok(BLUETOOTH),
            Some(oem) => {
                oem.validate()?;
                Ok(Driver {
                    inf: &oem.inf,
                    model: &oem.model,
                    digest: Some(&oem.digest),
                    ..BLUETOOTH
                })
            }
        }
    }

    #[derive(Clone)]
    pub(super) struct State {
        pub instance: String,
        pub hardware_ids: String,
        pub compatible_ids: String,
        pub service: String,
        pub inf: String,
        pub started: bool,
        pub oem: Option<Oem>,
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
            if let Some(hash) = driver.digest
                && (!has(&self.hardware_ids, driver.model)
                    || !self.oem.as_ref().is_some_and(|o| {
                        &o.digest == hash
                            && o.model.eq_ignore_ascii_case(driver.model)
                            && o.inf.eq_ignore_ascii_case(driver.inf)
                    }))
            {
                return Err("The recorded UB500 Bluetooth package or model changed.".into());
            }
            if !driver.service.eq_ignore_ascii_case(&self.service)
                || !driver.inf.eq_ignore_ascii_case(&self.inf)
            {
                return Err(format!(
                    "Expected {} ({}), found {} ({}). Refresh adapters and check the driver.",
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

    // Persist intent before changing a driver. Intent alone is never proof
    // of ownership. OS acceptance authorizes recovery even if PnP is slow.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    pub(super) enum Receipt {
        Binding = 1,
        Owned = 2,
        Restoring = 3,
    }

    #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(super) struct Record {
        pub phase: Receipt,
        pub oem: Option<Oem>,
    }

    pub(super) trait Journal {
        fn list(&self) -> Result<Vec<(String, Record)>, String>;
        fn record(&self, id: &str, receipt: Record) -> Result<(), String>;
        fn forget(&self, id: &str) -> Result<(), String>;
    }

    pub(super) fn restore_all(api: &(impl Backend + Journal)) -> Result<bool, String> {
        let entries = api.list()?;
        for (id, _) in &entries {
            super::instance_id(&format!("usb:2357:0604:{id}"))?;
        }
        let mut restart = false;
        let mut errors = Vec::new();
        for (id, receipt) in entries {
            match restore_one(api, &id, receipt) {
                Ok(reboot) => restart |= reboot,
                Err(error) => errors.push(format!("{id}: {error}")),
            }
        }
        if errors.is_empty() {
            return Ok(restart);
        }
        if restart {
            errors.push("Restart Windows before retrying.".into());
        }
        Err(format!(
            "Reconnect the original UB500 adapters to their original ports and retry. {}",
            errors.join(" ")
        ))
    }

    fn restore_one(
        api: &(impl Backend + Journal),
        id: &str,
        receipt: Record,
    ) -> Result<bool, String> {
        let state = api.read(id)?;
        if state.verify(id, bluetooth(receipt.oem.as_ref())?).is_ok() {
            // Windows may park a second Bluetooth adapter. The binding
            // itself is already restored even if the radio has not started.
            api.forget(id)?;
            return Ok(false);
        }
        state.verify(id, WINUSB)?;
        match receipt.phase {
            Receipt::Binding => Err(
                "The bind was interrupted. Review this UB500 and use Restore Bluetooth manually."
                    .into(),
            ),
            Receipt::Restoring => Ok(true),
            Receipt::Owned => change(api, id, true).map(|(_, restart)| restart),
        }
    }

    pub(super) fn change(
        api: &(impl Backend + Journal),
        id: &str,
        restore: bool,
    ) -> Result<(String, bool), String> {
        change_checked(api, id, restore, None)
    }

    pub(super) fn change_checked(
        api: &(impl Backend + Journal),
        id: &str,
        restore: bool,
        expected_inf: Option<&str>,
    ) -> Result<(String, bool), String> {
        let state = api.read(id)?;
        // The GUI passes the basename displayed at review only as a comparison.
        // Neither it nor a user profile supplies a package to install.
        if expected_inf.is_some_and(|inf| !state.inf.eq_ignore_ascii_case(inf))
            || (!restore && state.oem.is_some() && expected_inf.is_none())
        {
            return Err("Confirm the current Bluetooth INF on this UB500 before switching.".into());
        }
        let history = api
            .list()?
            .into_iter()
            .find(|(entry, _)| entry.eq_ignore_ascii_case(id))
            .map(|(_, r)| r);
        let origin = if restore {
            history.as_ref().and_then(|record| record.oem.as_ref())
        } else {
            state.oem.as_ref()
        };
        let bt = bluetooth(origin)?;
        let (from, to) = if restore { (WINUSB, bt) } else { (bt, WINUSB) };
        state.verify(id, from)?;
        let record = |phase| Record {
            phase,
            oem: origin.cloned(),
        };
        let tracked = history.is_some() || !restore;
        if !restore {
            if history
                .as_ref()
                .is_some_and(|old| old.oem.as_ref() != origin)
            {
                return Err("The saved Bluetooth package differs. Check the previous binding before retrying.".into());
            }
            api.record(id, record(Receipt::Binding))?;
        }
        let restart = match api.install(id, from, to) {
            Ok(restart) => restart,
            Err(error) => {
                if !restore && api.read(id).and_then(|s| s.verify(id, from)).is_ok() {
                    api.forget(id)?;
                }
                return Err(error);
            }
        };
        if tracked {
            api.record(
                id,
                record(if restore {
                    Receipt::Restoring
                } else {
                    Receipt::Owned
                }),
            )?;
        }
        if restart {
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
                && (state.started || restore)
            {
                if restore && tracked {
                    api.forget(id)?;
                }
                if !state.started {
                    return Ok((
                        "Bluetooth binding restored. Windows has not started this radio.".into(),
                        false,
                    ));
                }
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

    fn inbox(phase: Receipt) -> Record {
        Record { phase, oem: None }
    }

    struct Mock {
        state: RefCell<State>,
        entries: RefCell<Vec<(String, Record)>>,
        fail_record: Option<Receipt>,
        install_result: Result<bool, String>,
        calls: RefCell<Vec<(String, String)>>,
        started: bool,
    }

    impl Default for Mock {
        fn default() -> Self {
            Self {
                entries: RefCell::default(),
                fail_record: None,
                state: RefCell::new(State {
                    instance: FIRST.to_ascii_uppercase(),
                    hardware_ids: "USB\\VID_2357&PID_0604&REV_0200\0USB\\VID_2357&PID_0604\0\0"
                        .into(),
                    compatible_ids: "USB\\Class_E0&SubClass_01&Prot_01\0USB\\Class_E0\0\0".into(),
                    service: "BTHUSB".into(),
                    inf: "bth.inf".into(),
                    oem: None,
                    started: false, // Windows may have parked the second radio.
                }),
                install_result: Ok(false),
                calls: RefCell::default(),
                started: true,
            }
        }
    }

    impl Journal for Mock {
        fn list(&self) -> Result<Vec<(String, Record)>, String> {
            Ok(self.entries.borrow().clone())
        }
        fn record(&self, id: &str, receipt: Record) -> Result<(), String> {
            if self.fail_record == Some(receipt.phase) {
                return Err("journal unavailable".into());
            }
            self.forget(id)?;
            self.entries.borrow_mut().push((id.into(), receipt));
            Ok(())
        }
        fn forget(&self, id: &str) -> Result<(), String> {
            self.entries
                .borrow_mut()
                .retain(|(entry, _)| !entry.eq_ignore_ascii_case(id));
            Ok(())
        }
    }

    impl Backend for Mock {
        fn read(&self, _: &str) -> Result<State, String> {
            Ok(self.state.borrow().clone())
        }
        fn install(&self, id: &str, _: Driver, to: Driver) -> Result<bool, String> {
            self.calls.borrow_mut().push((id.into(), to.model.into()));
            if self.install_result == Ok(false) {
                let mut s = self.state.borrow_mut();
                s.service = to.service.into();
                s.inf = to.inf.into();
                s.oem = to.digest.map(|digest| Oem {
                    inf: to.inf.into(),
                    model: to.model.into(),
                    digest: *digest,
                });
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
                (FIRST.into(), r"USB\MS_COMP_WINUSB".into()),
                (FIRST.into(), BT_RADIO.into())
            ]
        );
        mock.state.borrow_mut().inf = "oem42.inf".into();
        assert!(change(&mock, id, false).is_err());
        mock.state.borrow_mut().service = "WinUSB".into();
        assert!(change(&mock, id, true).is_err());
        assert_eq!(mock.calls.borrow().len(), 2);
    }

    #[test]
    fn confirmed_oem_radio_restores_its_original_package_only() {
        let mock = Mock::default();
        let original = Oem {
            inf: "oem46.inf".into(),
            model: format!("{UB500}&REV_0200"),
            digest: [46; 32],
        };
        {
            let mut state = mock.state.borrow_mut();
            state.inf.clone_from(&original.inf);
            state.oem = Some(original.clone());
        }
        for invalid in [
            "oem.inf",
            r"..\oem46.inf",
            "oem-1.inf",
            "oem46.inf.exe",
            "oem46.inf\0",
        ] {
            assert!(
                Oem {
                    inf: invalid.into(),
                    ..original.clone()
                }
                .validate()
                .is_err()
            );
        }
        assert!(change(&mock, FIRST, false).is_err());
        assert!(change_checked(&mock, FIRST, false, Some("oem45.inf")).is_err());
        assert!(change_checked(&mock, SECOND, false, Some("oem46.inf")).is_err());
        mock.state.borrow_mut().oem.as_mut().unwrap().model = format!("{UB500}&REV_9999");
        assert!(change_checked(&mock, FIRST, false, Some("oem46.inf")).is_err());
        mock.state.borrow_mut().oem = Some(original.clone());
        assert!(mock.calls.borrow().is_empty());
        change_checked(&mock, FIRST, false, Some("oem46.inf")).unwrap();
        assert_eq!(mock.list().unwrap()[0].1.oem.as_ref(), Some(&original));
        assert_eq!(mock.state.borrow().inf, "winusb.inf");
        assert!(!restore_all(&mock).unwrap());
        assert_eq!(mock.state.borrow().oem.as_ref(), Some(&original));
        assert_eq!(
            mock.calls.borrow()[1],
            (FIRST.into(), original.model.clone())
        );
        assert!(mock.list().unwrap().is_empty());
        change_checked(&mock, FIRST, false, Some("oem46.inf")).unwrap();
        change(&mock, FIRST, true).unwrap();
        assert_eq!(mock.state.borrow().inf, "oem46.inf");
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

    #[test]
    fn uninstall_restores_only_tracked_windows_bindings_and_retries_safely() {
        let mut mock = Mock::default();
        change(&mock, FIRST, false).unwrap();
        assert_eq!(
            mock.list().unwrap(),
            [(FIRST.into(), inbox(Receipt::Owned))]
        );
        mock.state.borrow_mut().instance = SECOND.into();
        assert!(restore_all(&mock).is_err());
        mock.state.borrow_mut().instance = FIRST.into();
        mock.state.borrow_mut().inf = "oem12.inf".into();
        assert!(restore_all(&mock).is_err());
        assert_eq!(mock.calls.borrow().len(), 1);
        mock.state.borrow_mut().inf = "winusb.inf".into();
        mock.started = false;
        assert!(!restore_all(&mock).unwrap());
        assert!(mock.list().unwrap().is_empty());
        assert!(!restore_all(&mock).unwrap());
        assert_eq!(
            *mock.calls.borrow(),
            [
                (FIRST.into(), WINUSB.model.into()),
                (FIRST.into(), BLUETOOTH.model.into())
            ]
        );
        // A matching legacy radio that lacks a receipt is not adopted.
        mock.state.borrow_mut().service = "WinUSB".into();
        mock.state.borrow_mut().inf = "winusb.inf".into();
        assert!(!restore_all(&mock).unwrap());
        assert_eq!(mock.calls.borrow().len(), 2);
        change(&mock, FIRST, true).unwrap();
        assert!(mock.list().unwrap().is_empty());
    }

    #[test]
    fn successful_adapter_is_retired_while_missing_adapter_remains_retryable() {
        let mock = Mock::default();
        mock.record(SECOND, inbox(Receipt::Owned)).unwrap();
        change(&mock, FIRST, false).unwrap();
        assert!(restore_all(&mock).unwrap_err().contains(SECOND));
        assert_eq!(
            mock.list().unwrap(),
            [(SECOND.into(), inbox(Receipt::Owned))]
        );
        {
            let mut state = mock.state.borrow_mut();
            state.instance = SECOND.into();
            state.service = "WinUSB".into();
            state.inf = "winusb.inf".into();
        }
        assert!(!restore_all(&mock).unwrap());
        assert!(mock.list().unwrap().is_empty());
        assert_eq!(
            *mock.calls.borrow(),
            [
                (FIRST.into(), WINUSB.model.into()),
                (FIRST.into(), BLUETOOTH.model.into()),
                (SECOND.into(), BLUETOOTH.model.into()),
            ]
        );
    }

    #[test]
    fn reboot_and_timeout_preserve_recovery_without_repeating_mutations() {
        for pending_reboot in [true, false] {
            let mut mock = Mock {
                install_result: Ok(pending_reboot),
                started: false,
                ..Mock::default()
            };
            let result = change(&mock, FIRST, false);
            if pending_reboot {
                assert!(result.unwrap().1);
                mock.state.borrow_mut().service = "WinUSB".into();
                mock.state.borrow_mut().inf = "winusb.inf".into();
            } else {
                assert!(result.is_err());
            }
            assert_eq!(
                mock.list().unwrap(),
                [(FIRST.into(), inbox(Receipt::Owned))]
            );
            mock.install_result = Ok(true);
            assert!(restore_all(&mock).unwrap());
            assert_eq!(
                mock.list().unwrap(),
                [(FIRST.into(), inbox(Receipt::Restoring))]
            );
            assert!(restore_all(&mock).unwrap());
            mock.state.borrow_mut().service = "BTHUSB".into();
            mock.state.borrow_mut().inf = "bth.inf".into();
            assert!(!restore_all(&mock).unwrap());
            assert!(mock.list().unwrap().is_empty());
            assert_eq!(mock.calls.borrow().len(), 2);
        }
    }

    #[test]
    fn unconfirmed_bind_or_invalid_history_never_authorizes_uninstall() {
        let mut mock = Mock {
            fail_record: Some(Receipt::Binding),
            ..Mock::default()
        };
        assert!(change(&mock, FIRST, false).is_err());
        assert!(mock.calls.borrow().is_empty());
        mock.fail_record = Some(Receipt::Owned);
        assert!(change(&mock, FIRST, false).is_err());
        assert_eq!(
            mock.list().unwrap(),
            [(FIRST.into(), inbox(Receipt::Binding))]
        );
        assert!(restore_all(&mock).is_err());
        mock.fail_record = None;
        mock.record(FIRST, inbox(Receipt::Owned)).unwrap();
        mock.record("foreign", inbox(Receipt::Owned)).unwrap();
        assert!(restore_all(&mock).is_err());
        assert_eq!(mock.calls.borrow().len(), 1);
    }
}
