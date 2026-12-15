//! Serialized normal HCI bootstrap before Trouble takes ownership of event reads.

use std::time::Duration;

use bt_hci::ControllerToHostPacket;
use bt_hci_transport::{PacketKind, PacketToController, Transport};

use crate::{TransportError, TransportOptions, firmware};

const RESET: u16 = 0x0c03;
const READ_LOCAL_VERSION: u16 = 0x1001;
const READ_ROM_VERSION: u16 = 0xfc6d;
const DOWNLOAD_FIRMWARE: u16 = 0xfc20;

struct RawCommand<'a> {
    opcode: u16,
    params: &'a [u8],
}

impl PacketToController for RawCommand<'_> {
    const KIND: PacketKind = PacketKind::Cmd;
    fn size(&self) -> usize {
        3 + self.params.len()
    }
    fn write_hci<W: embedded_io::Write>(&self, mut writer: W) -> Result<(), W::Error> {
        let opcode = self.opcode.to_le_bytes();
        writer.write_all(&[opcode[0], opcode[1], self.params.len() as u8])?;
        writer.write_all(self.params)
    }
    async fn write_hci_async<W: embedded_io_async::Write>(
        &self,
        mut writer: W,
    ) -> Result<(), W::Error> {
        let opcode = self.opcode.to_le_bytes();
        writer
            .write_all(&[opcode[0], opcode[1], self.params.len() as u8])
            .await?;
        writer.write_all(self.params).await
    }
}

async fn command<T: Transport>(
    transport: &T,
    opcode: u16,
    params: &[u8],
    timeout: Duration,
) -> Result<Vec<u8>, TransportError>
where
    T::Error: std::fmt::Debug,
{
    if params.len() > 255 {
        return Err(TransportError::Hci(
            "command exceeds HCI parameter limit".into(),
        ));
    }
    tokio::time::timeout(timeout, async {
        transport
            .write(&RawCommand { opcode, params })
            .await
            .map_err(|error| TransportError::Hci(format!("command write: {error:?}")))?;
        let mut buffer = [0; 1024];
        loop {
            let packet = transport
                .read::<ControllerToHostPacket<'_>>(&mut buffer)
                .await
                .map_err(|error| TransportError::Hci(format!("command response: {error:?}")))?;
            if let ControllerToHostPacket::Event(event) = packet {
                let bytes = event.data;
                if event.kind.0 == 0x0e
                    && bytes.len() >= 4
                    && u16::from_le_bytes([bytes[1], bytes[2]]) == opcode
                {
                    if bytes[3] != 0 {
                        return Err(TransportError::Hci(format!(
                            "command 0x{opcode:04x} returned status 0x{:02x}",
                            bytes[3]
                        )));
                    }
                    return Ok(bytes[4..].to_vec());
                }
                if event.kind.0 == 0x0f
                    && bytes.len() >= 4
                    && u16::from_le_bytes([bytes[2], bytes[3]]) == opcode
                    && bytes[0] != 0
                {
                    return Err(TransportError::Hci(format!(
                        "command 0x{opcode:04x} rejected with status 0x{:02x}",
                        bytes[0]
                    )));
                }
                if event.kind.0 == 0x10 {
                    return Err(TransportError::Hci(
                        "controller reported a hardware error".into(),
                    ));
                }
            }
        }
    })
    .await
    .map_err(|_| TransportError::Timeout("HCI command complete"))?
}

#[derive(Debug)]
struct LocalVersion {
    hci_version: u8,
    hci_revision: u16,
    manufacturer: u16,
    lmp_subversion: u16,
}

impl LocalVersion {
    fn parse(bytes: &[u8]) -> Result<Self, TransportError> {
        if bytes.len() != 8 {
            return Err(TransportError::Hci(
                "invalid local version response length".into(),
            ));
        }
        Ok(Self {
            hci_version: bytes[0],
            hci_revision: u16::from_le_bytes([bytes[1], bytes[2]]),
            manufacturer: u16::from_le_bytes([bytes[4], bytes[5]]),
            lmp_subversion: u16::from_le_bytes([bytes[6], bytes[7]]),
        })
    }
}

// Fixed owner-provided UB500-Joycon2 v26 layout. No external payload or
// address options. Keep the vendor binaries unchanged on disk.
use std::sync::atomic::Ordering::SeqCst;
const SLOT: u32 = 0x801206a8;
const STOCK: u32 = 0x800445b9;
const ENTRY: u32 = 0x80111605;
const SHIM: [u8; 28] = [
    0xfd, 0x63, 0x05, 0x62, 0x05, 0xb2, 0x40, 0xea, 0, 0x65, 0x06, 0x72, 0x01, 0x61, 0x04, 0x6a,
    0x05, 0x97, 0, 0xef, 0x03, 0x63, 0, 0x65, 0xb9, 0x45, 0x04, 0x80,
];

// UB500-Joycon2 v28/v30 use exactly the same fixed layout with Return2.
fn trial_shim(hz400: bool) -> [u8; 28] {
    let mut image = SHIM;
    if hz400 {
        image[14] = 2;
    }
    image
}
fn mismatch() -> TransportError {
    TransportError::Firmware("Trial UB500 identity, firmware or RAM verification failed. Stop and unplug/reinsert the dedicated adapter.".into())
}
fn warm(v: &LocalVersion) -> bool {
    (v.manufacturer, v.hci_revision, v.lmp_subversion) == (0x5d, 0xdfc6, 0xd922)
}

async fn word<T: Transport>(t: &T, address: u32, d: Duration) -> Result<u32, TransportError>
where
    T::Error: std::fmt::Debug,
{
    let mut p = [0x20; 5];
    p[1..].copy_from_slice(&address.to_le_bytes());
    let data = command(t, 0xfc61, &p, d).await?;
    Ok(u32::from_le_bytes(data.try_into().map_err(|_| mismatch())?))
}
async fn selector<T: Transport>(
    t: &T,
    enable: bool,
    hz400: bool,
    d: Duration,
) -> Result<(), TransportError>
where
    T::Error: std::fmt::Debug,
{
    for (i, expected) in trial_shim(hz400).as_chunks::<4>().0.iter().enumerate() {
        if word(t, ENTRY - 1 + i as u32 * 4, d).await?.to_le_bytes() != *expected {
            return Err(mismatch());
        }
    }
    let actual = word(t, SLOT, d).await?;
    let target = if enable { ENTRY } else { STOCK };
    if actual == target {
        return Ok(());
    }
    if !matches!(actual, STOCK | ENTRY) {
        return Err(mismatch());
    }
    let mut p = [0x20; 9];
    p[1..5].copy_from_slice(&SLOT.to_le_bytes());
    p[5..].copy_from_slice(&target.to_le_bytes());
    command(t, 0xfc62, &p, d).await?;
    if word(t, SLOT, d).await? != target {
        return Err(mismatch());
    }
    Ok(())
}
pub(crate) async fn stop_search<T: Transport>(t: &T) -> Result<(), TransportError>
where
    T::Error: std::fmt::Debug,
{
    command(t, 0x200a, &[0], Duration::from_secs(2))
        .await
        .map(|_| ())
}
pub(crate) async fn restore<T: Transport>(t: &T, hz400: bool) -> Result<(), TransportError>
where
    T::Error: std::fmt::Debug,
{
    let d = Duration::from_secs(2);
    let v = LocalVersion::parse(&command(t, READ_LOCAL_VERSION, &[], d).await?)?;
    if !warm(&v) {
        return Err(mismatch());
    }
    selector(t, false, hz400, d).await
}

fn trial_payload(
    mut image: firmware::FirmwareImage,
    hz400: bool,
) -> Result<Vec<u8>, TransportError> {
    use sha2::{Digest, Sha256};
    if image.version != 0xdfc6d922
        || image.payload.len() != 30210
        || format!("{:x}", Sha256::digest(&image.payload))
            != "3c9b7008d0c0ba640beddbc195d1c141446c2cdb369ee905ae9522f98e1e20a4"
    {
        return Err(mismatch());
    }
    image.payload.extend_from_slice(&[0, 0]);
    image.payload.extend_from_slice(&trial_shim(hz400));
    Ok(image.payload)
}

async fn trial_firmware<T: Transport>(
    t: &T,
    options: &TransportOptions,
    mut v: LocalVersion,
    probe: &crate::trial::Probe,
    d: Duration,
) -> Result<String, TransportError>
where
    T::Error: std::fmt::Debug,
{
    let directory = options.firmware_directory.as_deref().ok_or_else(mismatch)?;
    if (probe.soak.is_some() && (!probe.hz400 || probe.protocol.is_some()))
        || (probe.hz400
            && ((probe.protocol.is_none() && probe.soak.is_none())
                || probe.study.is_some()
                || probe.wake_only))
    {
        return Err(TransportError::Configuration(
            "Invalid 400 Hz trial configuration".into(),
        ));
    }
    let payload = trial_payload(firmware::load(directory, 1)?, probe.hz400)?;
    let mut reuse = false;
    if warm(&v) {
        match word(t, SLOT, d).await? {
            ENTRY => reuse = true,
            STOCK => {
                // FC66 intentionally has no completion event.
                tokio::time::timeout(
                    d,
                    t.write(&RawCommand {
                        opcode: 0xfc66,
                        params: &[],
                    }),
                )
                .await
                .map_err(|_| mismatch())?
                .map_err(|_| mismatch())?;
                tokio::time::sleep(Duration::from_millis(500)).await;
                command(t, RESET, &[], d).await?;
                v = LocalVersion::parse(&command(t, READ_LOCAL_VERSION, &[], d).await?)?;
            }
            _ => return Err(mismatch()),
        }
    }
    if !reuse {
        if (
            v.manufacturer,
            v.hci_version,
            v.hci_revision,
            v.lmp_subversion,
        ) != (0x5d, 10, 11, 0x8761)
            || command(t, READ_ROM_VERSION, &[], d).await? != [1]
        {
            return Err(mismatch());
        }
        // v26 marks the last full block, without a trailing empty transfer.
        for (i, part) in payload.as_chunks::<252>().0.iter().enumerate() {
            let mut p = vec![i as u8 | if i == 119 { 0x80 } else { 0 }];
            p.extend_from_slice(part);
            let ack = command(t, DOWNLOAD_FIRMWARE, &p, d).await?;
            if ack.len() != 1 || ack[0] & 127 != i as u8 {
                return Err(mismatch());
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        command(t, RESET, &[], d).await?;
        if !warm(&LocalVersion::parse(
            &command(t, READ_LOCAL_VERSION, &[], d).await?,
        )?) {
            return Err(mismatch());
        }
    }
    probe.active.store(true, SeqCst);
    selector(t, true, probe.hz400, d).await?;
    probe.armed.fetch_add(1, SeqCst);
    Ok(format!(
        "UB500 {} RAM verified. Awaiting actual link interval.",
        if probe.hz400 { "v28" } else { "v26" }
    ))
}

pub(crate) async fn public_address<T: Transport>(t: &T) -> Result<[u8; 6], TransportError>
where
    T::Error: std::fmt::Debug,
{
    let bytes = command(t, 0x1009, &[], Duration::from_secs(3)).await?;
    let addr: [u8; 6] = bytes
        .try_into()
        .map_err(|_| TransportError::Hci("invalid Bluetooth address length".into()))?;
    if addr == [0; 6] || addr == [255; 6] {
        return Err(TransportError::Hci(
            "UB500 has no usable public address".into(),
        ));
    }
    Ok(addr)
}

pub(crate) async fn initialize_realtek<T: Transport>(
    transport: &T,
    options: &TransportOptions,
) -> Result<String, TransportError>
where
    T::Error: std::fmt::Debug,
{
    let timeout = Duration::from_millis(options.command_timeout_ms);
    command(transport, RESET, &[], timeout).await?;
    let version =
        LocalVersion::parse(&command(transport, READ_LOCAL_VERSION, &[], timeout).await?)?;
    let identity = format!(
        "manufacturer 0x{:04x}, HCI 0x{:02x}, revision 0x{:04x}, LMP 0x{:04x}",
        version.manufacturer, version.hci_version, version.hci_revision, version.lmp_subversion
    );
    if version.manufacturer != 0x005d {
        return Err(TransportError::Firmware(format!(
            "Expected Realtek UB500 ({identity})"
        )));
    }
    if let Some(probe) = &options.trial {
        return trial_firmware(transport, options, version, probe, timeout)
            .await
            .map_err(|e| TransportError::Firmware(e.to_string()));
    }
    // btrtl.c: IC_INFO(lmp_subversion, hci_revision, hci_version, bus).
    // Read Local Version returns version first, then the LE revision.
    if version.lmp_subversion != 0x8761 && (0x0a..=0x0e).contains(&version.hci_version) {
        // Patched firmware can advertise a newer Bluetooth core version.
        // Do not send any vendor download commands to a running controller.
        return Ok(format!(
            "Realtek firmware already running ({identity}); no download performed"
        ));
    }
    if (
        version.hci_version,
        version.hci_revision,
        version.lmp_subversion,
    ) != (0x0a, 0x000b, 0x8761)
    {
        return Err(TransportError::Firmware(format!(
            "Unsupported RTL8761BU profile ({identity}). No firmware was sent."
        )));
    }
    let directory = options.firmware_directory.as_deref().ok_or_else(|| TransportError::Firmware(
        "cold RTL8761BU requires a configured firmware directory containing unmodified rtl8761bu_fw.bin (and optional rtl8761bu_config.bin)".into()
    ))?;
    let rom = command(transport, READ_ROM_VERSION, &[], timeout).await?;
    if rom.len() != 1 {
        return Err(TransportError::Firmware(
            "invalid ROM version response".into(),
        ));
    }
    let image = firmware::load(directory, rom[0])?;
    for fragment in firmware::fragments(&image.payload) {
        let reply = command(transport, DOWNLOAD_FIRMWARE, &fragment, timeout).await?;
        // Match the sequence bits independently of the terminal-transfer marker.
        if reply.len() != 1 || reply[0] & 0x7f != fragment[0] & 0x7f {
            return Err(TransportError::Firmware(
                "download acknowledgement did not match the fragment".into(),
            ));
        }
    }
    let after = LocalVersion::parse(&command(transport, READ_LOCAL_VERSION, &[], timeout).await?)?;
    if after.manufacturer != 0x005d || after.lmp_subversion == 0x8761 {
        return Err(TransportError::Firmware(
            "could not confirm running Realtek firmware after initialization".into(),
        ));
    }
    command(transport, RESET, &[], timeout).await?;
    Ok(format!(
        "Normal vendor firmware initialized: container version {:08x}, ROM {}",
        image.version, rom[0]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bt_hci_transport::PacketToHost;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    struct ScriptedHci {
        events: Mutex<VecDeque<Vec<u8>>>,
        writes: Mutex<Vec<Vec<u8>>>,
    }

    impl ScriptedHci {
        fn new(events: Vec<Vec<u8>>) -> Self {
            Self {
                events: Mutex::new(events.into()),
                writes: Mutex::new(Vec::new()),
            }
        }
    }

    impl embedded_io::ErrorType for ScriptedHci {
        type Error = embedded_io::ErrorKind;
    }

    impl Transport for ScriptedHci {
        async fn read<'a, P: PacketToHost<'a>>(&self, rx: &'a mut [u8]) -> Result<P, Self::Error> {
            let event = self.events.lock().unwrap().pop_front();
            match event {
                Some(event) => P::read_hci(PacketKind::Event, &mut event.as_slice(), rx)
                    .map_err(|_| embedded_io::ErrorKind::InvalidData),
                None => std::future::pending().await,
            }
        }

        async fn write<P: PacketToController>(&self, value: &P) -> Result<(), Self::Error> {
            let mut data = Vec::new();
            value.write_hci(&mut data).unwrap();
            self.writes.lock().unwrap().push(data);
            Ok(())
        }
    }

    fn complete(opcode: u16, status: u8, payload: &[u8]) -> Vec<u8> {
        let opcode = opcode.to_le_bytes();
        let mut event = vec![
            0x0e,
            (4 + payload.len()) as u8,
            1,
            opcode[0],
            opcode[1],
            status,
        ];
        event.extend_from_slice(payload);
        event
    }

    #[test]
    fn usb_command_has_no_uart_h4_indicator() {
        let mut bytes = Vec::new();
        RawCommand {
            opcode: 0xfc6d,
            params: &[],
        }
        .write_hci(&mut bytes)
        .unwrap();
        assert_eq!(bytes, [0x6d, 0xfc, 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn command_ignores_unrelated_completions_and_rejects_controller_status() {
        let transport = ScriptedHci::new(vec![complete(0x1002, 0, &[]), complete(RESET, 0, &[7])]);
        assert_eq!(
            command(&transport, RESET, &[], Duration::from_secs(1))
                .await
                .unwrap(),
            [7]
        );
        let rejected = ScriptedHci::new(vec![complete(RESET, 0x0c, &[])]);
        assert!(matches!(
            command(&rejected, RESET, &[], Duration::from_secs(1)).await,
            Err(TransportError::Hci(_))
        ));
        let stalled = ScriptedHci::new(Vec::new());
        assert!(matches!(
            command(&stalled, RESET, &[], Duration::from_secs(1)).await,
            Err(TransportError::Timeout(_))
        ));
    }

    #[tokio::test]
    async fn running_firmware_is_not_forced_back_to_rom() {
        let transport = ScriptedHci::new(vec![
            complete(RESET, 0, &[]),
            complete(
                READ_LOCAL_VERSION,
                0,
                &[0x0b, 0x34, 0x12, 0x0b, 0x5d, 0, 0x78, 0x56],
            ),
        ]);
        let detail = initialize_realtek(&transport, &TransportOptions::default())
            .await
            .unwrap();
        assert!(detail.contains("already running"));
        assert_eq!(
            *transport.writes.lock().unwrap(),
            [vec![3, 0x0c, 0], vec![1, 0x10, 0]]
        );
    }

    #[tokio::test]
    async fn cold_rom_without_vendor_files_fails_before_download() {
        let transport = ScriptedHci::new(vec![
            complete(RESET, 0, &[]),
            complete(
                READ_LOCAL_VERSION,
                0,
                &[0x0a, 0x0b, 0, 0x0a, 0x5d, 0, 0x61, 0x87],
            ),
        ]);
        assert!(matches!(
            initialize_realtek(&transport, &TransportOptions::default()).await,
            Err(TransportError::Firmware(_))
        ));
        assert_eq!(transport.writes.lock().unwrap().len(), 2);
    }
    #[tokio::test]
    async fn ub500_cold_boot_and_warm_reopen_use_the_wire_order() {
        let options = TransportOptions {
            firmware_directory: Some(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/firmware"),
            ),
            ..Default::default()
        };
        let running = [0x0a, 0xc6, 0xdf, 0x0a, 0x5d, 0, 0x22, 0xd9];
        for rom in [0, 1] {
            let mut replies = vec![
                complete(RESET, 0, &[]),
                complete(
                    READ_LOCAL_VERSION,
                    0,
                    &[0x0a, 0x0b, 0, 0x0a, 0x5d, 0, 0x61, 0x87],
                ),
                complete(READ_ROM_VERSION, 0, &[rom]),
            ];
            let image =
                firmware::load(options.firmware_directory.as_deref().unwrap(), rom).unwrap();
            let count = image.payload.len() / 252 + 1;
            for n in 0..count {
                replies.push(complete(
                    DOWNLOAD_FIRMWARE,
                    0,
                    &[if n == 0 { 0 } else { ((n - 1) % 127 + 1) as u8 }],
                ));
            }
            replies.extend([
                complete(READ_LOCAL_VERSION, 0, &running),
                complete(RESET, 0, &[]),
                complete(RESET, 0, &[]),
                complete(READ_LOCAL_VERSION, 0, &running),
            ]);
            let hci = ScriptedHci::new(replies);
            initialize_realtek(&hci, &options).await.unwrap();
            assert!(
                initialize_realtek(&hci, &options)
                    .await
                    .unwrap()
                    .contains("already running")
            );
            let writes = hci.writes.lock().unwrap();
            assert_eq!(writes[2], [0x6d, 0xfc, 0]);
            assert_eq!(writes.len(), count + 7);
            assert_eq!(writes[3][3], 0);
            assert_ne!(writes[count + 2][3] & 0x80, 0);
            let bytes: Vec<_> = writes[3..count + 3]
                .iter()
                .flat_map(|w| w[4..].iter().copied())
                .collect();
            assert_eq!(bytes, image.payload);
        }
    }

    #[tokio::test]
    async fn reversed_or_unrecognized_rom_never_receives_vendor_commands() {
        for (ver, rev) in [(0x0b, 0x0a), (0x0a, 0x0e), (0x06, 0x0a)] {
            let hci = ScriptedHci::new(vec![
                complete(RESET, 0, &[]),
                complete(
                    READ_LOCAL_VERSION,
                    0,
                    &[ver, rev, 0, ver, 0x5d, 0, 0x61, 0x87],
                ),
            ]);
            let detail = initialize_realtek(&hci, &TransportOptions::default())
                .await
                .unwrap_err()
                .to_string();
            assert!(detail.contains(&format!(
                "HCI 0x{ver:02x}, revision 0x{rev:04x}, LMP 0x8761"
            )));
            assert_eq!(hci.writes.lock().unwrap().len(), 2);
        }
    }
    #[tokio::test(start_paused = true)]
    async fn v26_matches_owner_wire_layout_and_restores_selector() {
        check_trial_layout(false).await;
    }
    #[tokio::test(start_paused = true)]
    async fn v28_matches_owner_return2_and_restores_selector() {
        check_trial_layout(true).await;
    }
    async fn check_trial_layout(hz400: bool) {
        let opts = TransportOptions {
            trial: Some(std::sync::Arc::new(crate::trial::Probe {
                hz400,
                protocol: Some(Default::default()),
                ..Default::default()
            })),
            firmware_directory: Some(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/firmware"),
            ),
            ..Default::default()
        };
        let warm = [10, 198, 223, 10, 93, 0, 34, 217];
        let mut replies = vec![
            complete(RESET, 0, &[]),
            complete(READ_LOCAL_VERSION, 0, &warm),
            complete(0xfc61, 0, &STOCK.to_le_bytes()),
            complete(RESET, 0, &[]),
            complete(READ_LOCAL_VERSION, 0, &[10, 11, 0, 10, 93, 0, 97, 135]),
            complete(READ_ROM_VERSION, 0, &[1]),
        ];
        for n in 0..120 {
            replies.push(complete(0xfc20, 0, &[n]));
        }
        replies.push(complete(RESET, 0, &[]));
        for (from, to) in [(STOCK, ENTRY), (ENTRY, STOCK)] {
            replies.push(complete(READ_LOCAL_VERSION, 0, &warm));
            for part in trial_shim(hz400).as_chunks::<4>().0 {
                replies.push(complete(0xfc61, 0, part));
            }
            replies.extend([
                complete(0xfc61, 0, &from.to_le_bytes()),
                complete(0xfc62, 0, &[]),
                complete(0xfc61, 0, &to.to_le_bytes()),
            ]);
        }
        let t = ScriptedHci::new(replies);
        initialize_realtek(&t, &opts).await.unwrap();
        restore(&t, hz400).await.unwrap();
        let w = t.writes.lock().unwrap();
        assert_eq!(w[3], [0x66, 0xfc, 0]);
        let blocks: Vec<_> = w.iter().filter(|p| p.starts_with(&[0x20, 0xfc])).collect();
        assert_eq!(blocks.len(), 120);
        assert_eq!(blocks[119][3], 0xf7);
        let tail = &blocks[119][226..];
        assert_eq!(
            tail.iter().map(|b| format!("{b:02x}")).collect::<String>(),
            if hz400 {
                "0000fd63056205b240ea006506720161026a059700ef03630065b9450480"
            } else {
                "0000fd63056205b240ea006506720161046a059700ef03630065b9450480"
            }
        );
        let writes: Vec<_> = w.iter().filter(|p| p.starts_with(&[0x62, 0xfc])).collect();
        assert_eq!(writes.len(), 2);
        assert_eq!(&writes[0][3..], &[32, 168, 6, 18, 128, 5, 22, 17, 128]);
        assert_eq!(&writes[1][3..], &[32, 168, 6, 18, 128, 185, 69, 4, 128]);
    }
    #[tokio::test]
    async fn mismatch_never_writes_a_selector() {
        let t = ScriptedHci::new(vec![complete(0xfc61, 0, &[0; 4])]);
        assert!(
            selector(&t, true, false, Duration::from_secs(1))
                .await
                .is_err()
        );
        assert_eq!(t.writes.lock().unwrap().len(), 1);
        let mut image = firmware::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/firmware"),
            1,
        )
        .unwrap();
        image.payload[20] ^= 1;
        assert!(trial_payload(image, false).is_err());
    }
}
