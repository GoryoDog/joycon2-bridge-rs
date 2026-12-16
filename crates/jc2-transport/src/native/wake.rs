//! Registration and read-only diagnostics never share a write path.
//! Wire layout: ndeadly/switch2_controller_research, commands and memory_layout.
use super::*;
use serde_json::json;

const COUNT: u32 = 0x1fa000;
const HOSTS: [u32; 2] = [0x1fa008, 0x1fa030];

fn parse_field(reply: &[u8], address: u32, len: usize) -> Option<&[u8]> {
    if reply.get(..4)? != [len as u8, 0, 0, 0] || reply.get(4..8)? != address.to_le_bytes() {
        return None;
    }
    reply.get(8..8 + len)
}
fn classify(bytes: &[u8], local: [u8; 6]) -> &'static str {
    let mut printed = local;
    printed.reverse();
    if bytes == printed {
        "this_adapter"
    } else if bytes == local {
        "reversed"
    } else if bytes == [0; 6] || bytes == [255; 6] {
        "invalid"
    } else {
        "other_host"
    }
}

// Only request the count byte and six-byte address fields. Never read key slots.
pub(super) async fn inspect<const MTU: usize>(
    client: &Client<'_>,
    listener: &mut NotificationListener<'_, MTU>,
    command: &Characteristic<[u8]>,
    responses: &[(u16, usize)],
    profile: &GattProfile,
    local: [u8; 6],
) -> serde_json::Value {
    let mut slots = Vec::new();
    let mut count = None;
    for (i, address) in [COUNT, HOSTS[0], HOSTS[1]].into_iter().enumerate() {
        if i > count.unwrap_or(2) {
            break;
        }
        let len = if i == 0 { 1 } else { 6 };
        let mut payload = [len, 0x7e, 0, 0, 0, 0, 0, 0];
        payload[4..].copy_from_slice(&address.to_le_bytes());
        let cmd = ControllerCommand::new(2, 4, &payload);
        let failure = |reason| json!({"status":reason,"count":count,"slots":slots});
        let reply = match transact(client, listener, command, responses, profile, &cmd, 800).await {
            Ok(v) => v,
            Err(TransportError::CommandRejected { .. }) => return failure("rejected"),
            Err(_) => return failure("unavailable"),
        };
        let Some(bytes) = parse_field(&reply, address, len as usize) else {
            return failure("unexpected_reply");
        };
        if i == 0 {
            if bytes[0] > 2 {
                return failure("unknown_layout");
            }
            count = Some(usize::from(bytes[0]));
        } else {
            slots.push(classify(bytes, local));
        }
    }
    let status = if slots.contains(&"this_adapter") {
        "matched"
    } else if slots.is_empty() {
        "empty"
    } else {
        "unmatched"
    };
    json!({"status":status,"count":count,"slots":slots})
}

#[cfg(windows)]
fn aes_block(key: &[u8; 16], input: &[u8; 16]) -> Option<[u8; 16]> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Security::Cryptography::*;
    let mut handle = null_mut();
    let mut out = [0; 16];
    let mut written = 0;
    // SAFETY: Windows 11 pseudo-handle, CNG-owned key object and single
    // fixed-size buffers. Destroy the generated handle on both exit paths.
    unsafe {
        if BCryptGenerateSymmetricKey(
            BCRYPT_AES_ECB_ALG_HANDLE,
            &mut handle,
            null_mut(),
            0,
            key.as_ptr(),
            16,
            0,
        ) < 0
        {
            return None;
        }
        let result = BCryptEncrypt(
            handle,
            input.as_ptr(),
            16,
            null(),
            null_mut(),
            0,
            out.as_mut_ptr(),
            16,
            &mut written,
            0,
        );
        let destroyed = BCryptDestroyKey(handle);
        (result >= 0 && written == 16 && destroyed >= 0).then_some(out)
    }
}
#[cfg(not(windows))]
fn aes_block(_key: &[u8; 16], _input: &[u8; 16]) -> Option<[u8; 16]> {
    None
}

pub(super) fn confirmed_key(
    a: [u8; 16],
    b: [u8; 16],
    mut challenge: [u8; 16],
    reply: &[u8],
) -> Option<()> {
    let key = std::array::from_fn(|i| a[15 - i] ^ b[15 - i]);
    challenge.reverse();
    let expected = aes_block(&key, &challenge)?;
    let actual = reply.get(1..17)?;
    let diff = actual
        .iter()
        .zip(expected)
        .fold(0u8, |d, (x, y)| d | (x ^ y));
    (reply.first() == Some(&1) && diff == 0).then_some(())
}
// Switch 2 BLE Joy-Con trace, before 15/01. Identification is read-only.
pub(super) fn prelude() -> [ControllerCommand; 4] {
    [
        ControllerCommand::new(7, 1, &[]),
        ControllerCommand::new(2, 4, &[0x40, 0x7e, 0, 0, 0, 0x30, 1, 0]),
        ControllerCommand::new(0x10, 1, &[]),
        ControllerCommand::new(0x16, 1, &[]),
    ]
}
pub(super) fn vibration_setup() -> ControllerCommand {
    ControllerCommand::new(
        0x0a,
        8,
        &[
            1, 255, 255, 255, 255, 255, 255, 255, 255, 0x35, 0, 0x46, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
    )
}
pub(super) fn finish_setup(flags: u8) -> [ControllerCommand; 4] {
    [
        ControllerCommand::new(12, 2, &[flags, 0, 0, 0]),
        vibration_setup(),
        ControllerCommand::new(17, 1, &[]),
        ControllerCommand::new(12, 4, &[flags, 0, 0, 0]),
    ]
}
#[test]
fn wake_initializes_before_exchange_and_never_rewrites_the_committed_key() {
    let commands = prelude()
        .into_iter()
        .chain(wake_commands([1; 6], [[1; 16], [2; 16]]))
        .chain(finish_setup(0x37));
    let sequence = commands.map(|c| (c.id, c.bytes[3])).collect::<Vec<_>>();
    assert_eq!(
        sequence,
        [
            (7, 1),
            (2, 4),
            (16, 1),
            (22, 1),
            (21, 1),
            (21, 4),
            (21, 2),
            (21, 3),
            (12, 2),
            (10, 8),
            (17, 1),
            (12, 4)
        ]
    );
    assert_eq!(&prelude()[1].bytes[8..], &[64, 126, 0, 0, 0, 48, 1, 0]);
}
#[test]
fn pairing_fields_validate_echo_and_exclude_key_bytes() {
    let local = [1, 2, 3, 4, 5, 6];
    let r = [6, 0, 0, 0, 8, 160, 31, 0, 6, 5, 4, 3, 2, 1, 99];
    assert_eq!(
        classify(parse_field(&r, HOSTS[0], 6).unwrap(), local),
        "this_adapter"
    );
    assert_eq!(classify(&local, local), "reversed");
    assert_eq!(classify(&[0; 6], local), "invalid");
    assert!(parse_field(&r, HOSTS[1], 6).is_none());
    assert!(parse_field(&r[..13], HOSTS[0], 6).is_none());
}

#[cfg(windows)]
#[test]
fn console_challenge_vector_and_corrupt_reply() {
    let a = 0x3503e92982877124bea80c664615834bu128.to_be_bytes();
    let b = 0x5cf6ee792cdf05e1ba2b6325c41a5f10u128.to_be_bytes();
    let c = 0x6fc6df8ad8fedf15bb8c15e91f320544u128.to_be_bytes();
    let mut reply = vec![1];
    reply.extend(0x134c97f511b9b6dd4d86fd40f536e9edu128.to_be_bytes());
    assert!(confirmed_key(a, b, c, &reply).is_some());
    reply[16] ^= 1;
    assert!(confirmed_key(a, b, c, &reply).is_none());
}

// Nintendo Find Controller payload. The peer is already in HCI octet order.
// This is an explicit, bounded diagnostic. No saved host data is changed.
fn search_data(peer: [u8; 6]) -> [u8; 31] {
    let mut data = [0; 31];
    data[..12].copy_from_slice(&[2, 1, 0x18, 15, 0xff, 0x53, 5, 3, 0, 1, 0, 0x80]);
    data[12..18].copy_from_slice(&peer);
    data[18] = 1;
    data
}
pub(super) async fn search(
    stack: &trouble_host::Stack<'_, UsbController, PacketPool521>,
    peer: [u8; 6],
) -> Result<(), TransportError> {
    use bt_hci::{
        cmd::le::{LeSetAdvData, LeSetAdvEnable, LeSetAdvParams},
        param::{AdvChannelMap, AdvFilterPolicy, AdvKind},
    };
    let interval = bt_hci::param::Duration::from_millis(100);
    stack
        .command(LeSetAdvParams::new(
            interval,
            interval,
            AdvKind::AdvNonconnInd,
            AddrKind::PUBLIC,
            AddrKind::PUBLIC,
            BdAddr::new([0; 6]),
            AdvChannelMap::ALL,
            AdvFilterPolicy::Unfiltered,
        ))
        .await
        .map_err(ble)?;
    stack
        .command(LeSetAdvData::new(19, search_data(peer)))
        .await
        .map_err(ble)?;
    stack.command(LeSetAdvEnable::new(true)).await.map_err(ble)
}

#[test]
fn search_advertisement_has_one_saved_target() {
    let data = search_data([6, 5, 4, 3, 2, 1]);
    assert_eq!(
        &data[..19],
        &[
            2, 1, 24, 15, 255, 83, 5, 3, 0, 1, 0, 128, 6, 5, 4, 3, 2, 1, 1
        ]
    );
    assert_eq!(&data[19..], &[0; 12]);
}
