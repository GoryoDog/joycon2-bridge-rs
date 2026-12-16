//! Normal GATT startup profiles. UUIDs are discovered; ATT handles are not fixed.
//!
//! Use the v12 MTU and command framing with the report ID of the actual side.
//! The left command characteristic is corroborated by the pinned Switch2Native
//! source; its raw-HCI hardware acceptance is still NOT_RUN. No proprietary
//! pairing/key-exchange or controller firmware modification is performed here.

use std::collections::BTreeMap;

use jc2_core::Side;
use serde::{Deserialize, Serialize};

use crate::TransportError;

pub const LEFT_PROFILE_ID: &str = "joycon2-left-gatt-v2";
pub const RIGHT_PROFILE_ID: &str = "joycon2-right-gatt-v13";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResponseCharacteristic {
    pub uuid: String,
    pub prefix_bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GattProfile {
    pub id: String,
    pub side: Side,
    pub service_uuid: String,
    pub input_uuid: String,
    pub common_input_uuid: Option<String>,
    pub control_uuid: String,
    pub command_uuid: String,
    pub command_prefix_bytes: usize,
    pub responses: Vec<ResponseCharacteristic>,
    pub report_rate_descriptor_uuid: String,
    pub feature_flags: u8,
    pub input_mode: u8,
    /// Opaque vendor descriptor value, not a duration or a promise of report Hz.
    pub report_rate_value: u16,
    pub request_motion_configuration: bool,
}

// Input IDs on the physical BLE link are independent of the virtual pad.
fn packed_id(side: Side) -> u8 {
    match side {
        Side::Left => 0x07,
        Side::Right => 0x08,
    }
}

impl GattProfile {
    pub fn for_side(side: Side) -> Self {
        let right = side == Side::Right;
        let mut responses = vec![ResponseCharacteristic {
            uuid: "c765a961-d9d8-4d36-a20a-5315b111836a".into(),
            prefix_bytes: 0,
        }];
        if right {
            responses.push(ResponseCharacteristic {
                uuid: "640ca58e-0e88-410c-a7f3-426faf2b690b".into(),
                prefix_bytes: 15,
            });
        }
        Self {
            id: if right {
                RIGHT_PROFILE_ID
            } else {
                LEFT_PROFILE_ID
            }
            .into(),
            side,
            service_uuid: "ab7de9be-89fe-49ad-828f-118f09df7fd0".into(),
            input_uuid: if right {
                "d5a9e01e-2ffc-4cca-b20c-8b67142bf442"
            } else {
                "cc1bbbb5-7354-4d32-a716-a81cb241a32a"
            }
            .into(),
            common_input_uuid: Some("ab7de9be-89fe-49ad-828f-118f09df7fd2".into()),
            control_uuid: "00c5af5d-1964-4e30-8f51-1956f96bd282".into(),
            command_uuid: if right {
                "65a724b3-f1e7-4a61-8078-a342376b27ff"
            } else {
                "649d4ac9-8eb7-4e6c-af44-1ea54fe5f005"
            }
            .into(),
            command_prefix_bytes: if right { 17 } else { 0 },
            responses,
            report_rate_descriptor_uuid: "679d5510-5a24-4dee-9557-95df80486ecb".into(),
            feature_flags: 0x37,
            input_mode: packed_id(side),
            report_rate_value: 0x0085,
            request_motion_configuration: true,
        }
    }

    pub fn validate(&self) -> Result<(), TransportError> {
        if self.input_mode != packed_id(self.side) {
            return Err(TransportError::Configuration(format!(
                "report 0x{:02x} is not the packed input for {:?} Joy-Con 2",
                self.input_mode, self.side
            )));
        }
        if self.id.is_empty()
            || self.responses.is_empty()
            || self.responses.len() > 4
            || self.command_prefix_bytes > 32
            || self.responses.iter().any(|r| r.prefix_bytes > 32)
        {
            return Err(TransportError::Configuration(
                "invalid GATT profile limits".into(),
            ));
        }
        for value in [
            &self.service_uuid,
            &self.input_uuid,
            &self.control_uuid,
            &self.command_uuid,
            &self.report_rate_descriptor_uuid,
        ]
        .into_iter()
        .chain(self.common_input_uuid.iter())
        .chain(self.responses.iter().map(|r| &r.uuid))
        {
            uuid::Uuid::parse_str(value).map_err(|_| {
                TransportError::Configuration(format!("invalid UUID in profile {}", self.id))
            })?;
        }
        Ok(())
    }

    pub(crate) fn select_for_calibration(&self, common: bool) -> ControllerCommand {
        let id = if common { 0x05 } else { self.input_mode };
        ControllerCommand::new(0x03, 0x0a, &[id, 0, 0, 0])
    }

    pub(crate) fn player_one_light(&self) -> Vec<u8> {
        // Both halves represent the same logical player. This is the LED
        // command family (0x09/07), independent of the report selector.
        self.frame_command(&ControllerCommand::new(
            0x09,
            0x07,
            &[1, 0, 0, 0, 0, 0, 0, 0],
        ))
    }

    pub fn startup_commands(&self) -> Vec<ControllerCommand> {
        vec![
            ControllerCommand::new(0x0c, 0x02, &[self.feature_flags, 0, 0, 0]),
            ControllerCommand::new(0x11, 0x01, &[]),
            ControllerCommand::new(0x0c, 0x04, &[self.feature_flags, 0, 0, 0]),
            self.select_for_calibration(false),
        ]
    }

    pub fn frame_command(&self, command: &ControllerCommand) -> Vec<u8> {
        let mut wire = vec![0; self.command_prefix_bytes];
        wire.extend_from_slice(&command.bytes);
        wire
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRegistry {
    profiles: BTreeMap<String, GattProfile>,
}

impl Default for ProfileRegistry {
    fn default() -> Self {
        let profiles = [Side::Left, Side::Right]
            .into_iter()
            .map(GattProfile::for_side)
            .map(|profile| (profile.id.clone(), profile))
            .collect();
        Self { profiles }
    }
}

impl ProfileRegistry {
    pub fn register(&mut self, profile: GattProfile) -> Result<(), TransportError> {
        profile.validate()?;
        if self.profiles.contains_key(&profile.id) {
            return Err(TransportError::Configuration(
                "profile ID is already registered; use a new versioned ID".into(),
            ));
        }
        self.profiles.insert(profile.id.clone(), profile);
        Ok(())
    }

    pub fn resolve(&self, id: &str, side: Side) -> Result<&GattProfile, TransportError> {
        let profile = self.profiles.get(id).ok_or_else(|| {
            TransportError::Configuration(format!("unknown controller profile {id}"))
        })?;
        profile.validate()?;
        if profile.side != side {
            return Err(TransportError::Configuration(
                "controller side and GATT profile disagree".into(),
            ));
        }
        Ok(profile)
    }

    pub fn profiles(&self) -> impl Iterator<Item = &GattProfile> {
        self.profiles.values()
    }
}

#[derive(Debug, Clone)]
pub struct ControllerCommand {
    pub id: u8,
    pub bytes: Vec<u8>,
}

impl ControllerCommand {
    pub fn new(id: u8, subcommand: u8, payload: &[u8]) -> Self {
        assert!(
            payload.len() <= 255,
            "controller command payload exceeds protocol length"
        );
        let mut bytes = vec![id, 0x91, 1, subcommand, 0, payload.len() as u8, 0, 0];
        bytes.extend_from_slice(payload);
        Self { id, bytes }
    }
}

/// Both known response characteristics are accepted, but only for the serialized
/// outstanding command. Offset 3 echoes the subcommand in both observed 0x11
/// responses (ndeadly/switch2_controller_research a3306b47, commands.md).
pub(crate) fn response_payload(
    value: &[u8],
    prefix: usize,
    expected_command: u8,
    expected_subcommand: u8,
) -> Option<Result<&[u8], TransportError>> {
    let body = value.get(prefix..)?;
    if body.len() < 8 || body[0] != expected_command || body[3] != expected_subcommand {
        return None;
    }
    if body[1] != 1 {
        return Some(Err(TransportError::CommandRejected {
            command: expected_command,
            subcommand: expected_subcommand,
            status: body[1],
        }));
    }
    // Byte 1 is the direction. Pairing and SPI inspection must also see
    // the Bluetooth transport and the positive ACK observed on these commands.
    if (expected_command == 0x15
        || matches!(
            (expected_command, expected_subcommand),
            (3, 7 | 9) | (2, 4) | (7 | 16 | 22, 1)
        ))
        && (body[2] != 1 || body[5] != 0x78)
    {
        return Some(Err(TransportError::CommandRejected {
            command: expected_command,
            subcommand: expected_subcommand,
            status: body[5],
        }));
    }
    Some(Ok(&body[8..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_startup_preserves_framing_and_selects_the_right_input() {
        let profile = GattProfile::for_side(Side::Right);
        let commands = profile.startup_commands();
        assert_eq!(
            commands[0].bytes,
            [0x0c, 0x91, 1, 2, 0, 4, 0, 0, 0x37, 0, 0, 0]
        );
        assert_eq!(commands[1].bytes, [0x11, 0x91, 1, 1, 0, 0, 0, 0]);
        assert_eq!(
            commands[3].bytes,
            [3, 0x91, 1, 0x0a, 0, 4, 0, 0, 8, 0, 0, 0]
        );
        let wire = profile.frame_command(&commands[0]);
        assert_eq!(&wire[..17], &[0; 17]);
        assert_eq!(&wire[17..], commands[0].bytes);
        assert_eq!(profile.report_rate_value.to_le_bytes(), [0x85, 0]);
        assert_eq!(GattProfile::for_side(Side::Left).command_prefix_bytes, 0);
    }

    #[test]
    fn side_input_matches_its_characteristic_at_startup_and_after_calibration() {
        for (side, id, prefix, uuid) in [
            (Side::Left, 7, 0, "cc1bbbb5-7354-4d32-a716-a81cb241a32a"),
            (Side::Right, 8, 17, "d5a9e01e-2ffc-4cca-b20c-8b67142bf442"),
        ] {
            let mut profile = GattProfile::for_side(side);
            assert_eq!(profile.input_uuid, uuid);
            let mut expected = vec![0; prefix];
            expected.extend([3, 0x91, 1, 10, 0, 4, 0, 0, id, 0, 0, 0]);
            assert_eq!(
                profile.frame_command(&profile.startup_commands()[3]),
                expected
            );
            assert_eq!(
                profile.frame_command(&profile.select_for_calibration(false)),
                expected
            );
            let mut light = vec![0; prefix];
            light.extend([9, 0x91, 1, 7, 0, 8, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
            assert_eq!(profile.player_one_light(), light);
            profile.input_mode = 9;
            assert!(profile.validate().is_err());
            profile.input_mode = if id == 7 { 8 } else { 7 };
            assert!(profile.validate().is_err());
        }
    }

    #[test]
    fn acknowledgements_cannot_match_unrelated_or_truncated_reports() {
        assert!(response_payload(&[0x11, 1, 0, 3, 0, 0, 0, 0], 0, 0x0c, 4).is_none());
        assert!(response_payload(&[0x0c, 1], 0, 0x0c, 4).is_none());
        let mut second = vec![0; 15];
        second.extend_from_slice(&[0x0c, 1, 0, 4, 0, 0, 0, 0, 0xaa]);
        assert_eq!(
            response_payload(&second, 15, 0x0c, 4).unwrap().unwrap(),
            [0xaa]
        );
        second[16] = 2;
        assert!(response_payload(&second, 15, 0x0c, 4).unwrap().is_err());
    }

    #[test]
    fn delayed_startup_ack_cannot_replace_motion_configuration() {
        for prefix in [0, 15] {
            let mut delayed = vec![0; prefix];
            delayed.extend_from_slice(&[0x11, 1, 1, 1, 0x10, 0x78, 0, 0, 1, 0, 0, 0]);
            assert!(response_payload(&delayed, prefix, 0x11, 3).is_none());
            let mut actual = vec![0; prefix];
            actual.extend_from_slice(&[0x11, 1, 1, 3, 0x10, 0x78, 0, 0, 1, 0x20, 3]);
            actual.resize(prefix + 37, 0);
            let bytes = response_payload(&actual, prefix, 0x11, 3).unwrap().unwrap();
            assert_eq!(bytes.len(), 29);
            assert_eq!(&bytes[..3], &[1, 0x20, 3]);
        }
    }

    #[test]
    fn unknown_profile_and_side_mismatch_fail_explicitly() {
        let registry = ProfileRegistry::default();
        assert!(registry.resolve("unknown", Side::Left).is_err());
        assert!(registry.resolve(RIGHT_PROFILE_ID, Side::Left).is_err());
    }
}

#[test]
fn magnetic_reports_require_explicit_flags_and_restore_side_input() {
    for (side, id) in [(Side::Left, 7), (Side::Right, 8)] {
        let mut profile = GattProfile::for_side(side);
        assert_eq!(profile.feature_flags & 0x80, 0);
        profile.feature_flags |= 0x80;
        let commands = profile.startup_commands();
        for index in [0, 2] {
            assert_eq!(commands[index].bytes[8], 0xb7);
        }
        assert_eq!(
            profile.select_for_calibration(true).bytes,
            [3, 0x91, 1, 10, 0, 4, 0, 0, 5, 0, 0, 0]
        );
        assert_eq!(profile.select_for_calibration(false).bytes[8], id);
    }
}
#[test]
fn registration_requires_bluetooth_ack_not_just_direction() {
    for (cmd, sub) in [(21, 1), (21, 4), (21, 2), (21, 3), (3, 7), (3, 9), (2, 4)] {
        let mut packet = [cmd, 1, 1, sub, 16, 0x78, 0, 0, 1];
        assert!(response_payload(&packet, 0, cmd, sub).unwrap().is_ok());
        packet[5] = 0;
        assert!(response_payload(&packet, 0, cmd, sub).unwrap().is_err());
        packet[5] = 0x78;
        packet[2] = 0;
        assert!(response_payload(&packet, 0, cmd, sub).unwrap().is_err());
    }
}
