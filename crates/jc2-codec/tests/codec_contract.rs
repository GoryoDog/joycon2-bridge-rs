// SPDX-License-Identifier: GPL-3.0-only
// Synthetic vectors describe known analytic inputs; public capture vectors are
// attributed separately in fixtures/README.md. No private captures are included.

use jc2_codec::{
    BiasCalibration, BiasOrigin, ConfigurationOrigin, DecodeError, Decoder, MotionConfig,
    MotionError, decode_controls, parse_header,
};
use jc2_core::{AdapterId, Button, ControllerId, RawReport, ReportFormat, Side};

fn report(payload: &[u8], side: Side, time: u64) -> RawReport {
    let mut bytes = vec![0; 63];
    let length = if side == Side::Right { 15 } else { 14 };
    bytes[length] = payload.len() as u8;
    bytes[length + 1..length + 1 + payload.len()].copy_from_slice(payload);
    bytes[5..8].copy_from_slice(&[0, 8, 128]); // neutral 12-bit stick
    RawReport {
        adapter_id: AdapterId("synthetic-adapter".into()),
        controller_id: ControllerId("synthetic-controller".into()),
        side,
        format: ReportFormat::RawGatt,
        received_micros: time,
        bytes,
    }
}

fn put(bytes: &mut [u8], position: &mut usize, value: u64, width: usize) {
    for bit in 0..width {
        bytes[*position / 8] |= (((value >> bit) & 1) as u8) << (*position % 8);
        *position += 1;
    }
}

/// Analytic axis rotation. Its expected increment is defined by the test, not by
/// the decoder's quaternion or rotation-vector functions.
fn compact(tick: u16, duration: u16, angle: f64, axis: usize) -> Vec<u8> {
    let mut data = vec![0; 30];
    let mut bit = 0;
    put(&mut data, &mut bit, u64::from(tick), 12);
    put(&mut data, &mut bit, u64::from(duration), 12);
    put(&mut data, &mut bit, 12, 8);
    let mut q = [0.0; 4];
    q[0] = (angle / 2.0).cos();
    q[axis + 1] = (angle / 2.0).sin();
    let largest = if q[0].abs() >= q[axis + 1].abs() {
        0
    } else {
        axis + 1
    };
    put(&mut data, &mut bit, largest as u64, 2);
    for (index, width) in [32, 31, 31].into_iter().enumerate() {
        let ratio = q[(largest + index + 1) % 4] / q[largest];
        let encoded = ((ratio + 1.0) * (1u64 << (width - 1)) as f64).round() as u64;
        put(&mut data, &mut bit, encoded.min((1u64 << width) - 1), width);
    }
    put(&mut data, &mut bit, 0, 32);
    put(&mut data, &mut bit, 0, 32);
    put(&mut data, &mut bit, 1 << 28, 32); // exactly 1/8 of 8g = 1g
    put(&mut data, &mut bit, 0x1234, 16);
    assert_eq!(bit, 240);
    data
}

/// Pattern 1: identity first quaternion; +1/4-range acceleration on Z;
/// +1/8-range angular rate on Z in its second interval.
fn mixed(density: u8) -> Vec<u8> {
    let mut data = vec![0; 40];
    let mut bit = 0;
    put(&mut data, &mut bit, 8, 12);
    put(&mut data, &mut bit, 8, 12);
    put(&mut data, &mut bit, 13, 8);
    put(&mut data, &mut bit, u64::from(density), 2);
    put(&mut data, &mut bit, 0, 2);
    for width in [24, 23, 23] {
        put(&mut data, &mut bit, 1 << (width - 1), width);
    }
    for value in [0, 0, 1 << 19] {
        put(&mut data, &mut bit, value, 22);
    }
    for value in [0, 0, 1 << 18] {
        put(&mut data, &mut bit, value, 22);
    }
    for value in [0, 0, 1 << 19] {
        put(&mut data, &mut bit, value, 22);
    }
    put(&mut data, &mut bit, 0x7654, 16);
    assert_eq!(bit, 320);
    data
}

fn sparse_pattern3() -> Vec<u8> {
    let mut data = vec![0; 40];
    let mut bit = 0;
    put(&mut data, &mut bit, 500, 12);
    put(&mut data, &mut bit, 300, 12);
    put(&mut data, &mut bit, 15, 8);
    put(&mut data, &mut bit, 3, 2);
    put(&mut data, &mut bit, 0, 2);
    for width in [22, 21, 21] {
        put(&mut data, &mut bit, 1 << (width - 1), width);
    }
    for (sample, width) in [14, 13, 14].into_iter().enumerate() {
        if sample != 0 {
            for _ in 0..3 {
                put(&mut data, &mut bit, 0, 16);
            }
        }
        for value in [0, 0, 1 << (width - 2)] {
            put(&mut data, &mut bit, value, width);
        }
    }
    assert_eq!(bit, 319);
    put(&mut data, &mut bit, 1, 1); // preserved, not required to be zero
    data
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tolerance,
        "{actual} differs from {expected} by more than {tolerance}"
    );
}

#[test]
fn raw_gatt_and_prefixed_reports_have_explicit_equivalent_framing() {
    for side in [Side::Left, Side::Right] {
        let mut raw = report(&compact(10, 4, 0.0, 2), side, 10_000);
        raw.bytes[2] = 0b1010_0101;
        raw.bytes[3] = 0b1101_0001;
        raw.bytes[5..8].copy_from_slice(&[0x23, 0x61, 0x45]);
        raw.bytes[9..11].copy_from_slice(&(-123i16).to_le_bytes());
        raw.bytes[11..13].copy_from_slice(&456i16.to_le_bytes());
        raw.bytes[13] = 72;
        let expected = decode_controls(&raw).unwrap();
        assert_eq!(expected.stick_raw, [0x123, 0x456]);
        let optical = expected.optical.as_ref().unwrap();
        assert_eq!((optical.dx, optical.dy, optical.surface), (-123, 456, 72));
        assert!(expected.buttons.contains(&Button::Sl));
        assert!(expected.buttons.contains(&Button::Sr));
        match side {
            Side::Left => {
                assert!(expected.buttons.contains(&Button::DpadDown));
                assert!(expected.buttons.contains(&Button::StickLeft));
                assert!(expected.buttons.contains(&Button::Capture));
                assert!(!expected.buttons.contains(&Button::Chat));
            }
            Side::Right => {
                assert!(expected.buttons.contains(&Button::B));
                assert!(expected.buttons.contains(&Button::StickRight));
                assert!(expected.buttons.contains(&Button::Home));
                assert!(expected.buttons.contains(&Button::Chat));
            }
        }
        let a = Decoder::default().decode(&raw).unwrap();
        let mut prefixed = raw.clone();
        prefixed.format = ReportFormat::ReportIdPrefixed;
        prefixed
            .bytes
            .insert(0, if side == Side::Left { 7 } else { 8 });
        let b = Decoder::default().decode(&prefixed).unwrap();
        assert_eq!(a.motion, b.motion);
        assert_eq!(a.controls.buttons, b.controls.buttons);
        assert_eq!(a.controls.stick_raw, b.controls.stick_raw);
        prefixed.bytes[0] = 5;
        assert!(matches!(
            Decoder::default().decode(&prefixed),
            Err(DecodeError::ReportId { .. })
        ));
    }
}

#[test]
fn all_report_truncations_and_wrong_sizes_are_rejected() {
    let original = report(&compact(10, 4, 0.0, 2), Side::Right, 10_000);
    for length in 0..63 {
        let mut short = original.clone();
        short.bytes.truncate(length);
        assert!(matches!(
            Decoder::default().decode(&short),
            Err(DecodeError::ReportLength { .. })
        ));
    }
    let mut long = original;
    long.bytes.push(0);
    assert!(matches!(
        Decoder::default().decode(&long),
        Err(DecodeError::ReportLength { .. })
    ));
}

#[test]
fn density_selector_phase2_uses_bit0_for_accel_and_bit1_for_gyro() {
    // Numeric expectations use the configured physical ranges, not decoder output.
    for (density, expected_accel, expected_gyro) in [
        (0, 19.6133, 4.363323125),
        (1, 4.903325, 4.363323125),
        (2, 19.6133, 1.09083075),
        (3, 4.903325, 1.09083075),
    ] {
        let decoded = Decoder::default()
            .decode(&report(&mixed(density), Side::Right, 20_000))
            .unwrap();
        assert!(decoded.motion_error.is_none());
        let frame = decoded.motion.unwrap();
        assert_eq!(frame.density, Some(density));
        assert_eq!(frame.samples.len(), 2);
        assert_eq!(frame.scalar_candidate_raw, Some(0x7654));
        assert!(!frame.samples[0].gyro_valid);
        near(frame.samples[0].acceleration_m_s2[2], expected_accel, 1e-12);
        near(frame.samples[1].acceleration_m_s2[2], expected_accel, 1e-12);
        near(
            frame.samples[1].angular_velocity_rad_s.unwrap()[2],
            expected_gyro,
            1e-12,
        );
        near(
            frame.samples[1].rotation_delta_rad.unwrap()[2],
            expected_gyro * 0.005,
            1e-12,
        );
    }
}

#[test]
fn analytic_rotations_survive_tick_wrap_and_quaternion_selector_changes() {
    for axis in 0..3 {
        for initial in [0.0, 1.56, -1.58, 3.13, -3.15] {
            let mut decoder = Decoder::default();
            let seed = decoder
                .decode(&report(
                    &compact(4094, 4, initial, axis),
                    Side::Right,
                    100_000,
                ))
                .unwrap();
            assert!(!seed.motion.unwrap().samples[0].gyro_valid);
            let frame = decoder
                .decode(&report(
                    &compact(2, 4, initial + 0.004, axis),
                    Side::Right,
                    106_000,
                ))
                .unwrap()
                .motion
                .unwrap();
            let sample = &frame.samples[0];
            assert_eq!(sample.unwrapped_end_tick, 8194);
            assert_eq!(sample.effective_gyro_interval_ticks, 4);
            near(sample.acceleration_m_s2[2], 9.80665, 1e-12);
            near(sample.sample_time_host_micros.unwrap(), 105_000.0, 1e-9);
            for component in 0..3 {
                near(
                    sample.angular_velocity_rad_s.unwrap()[component],
                    if component == axis { 0.8 } else { 0.0 },
                    1e-5,
                );
            }
        }
    }
}

#[test]
fn malformed_motion_preserves_button_release_and_does_not_commit_history() {
    let mut decoder = Decoder::default();
    let mut pressed = report(&compact(100, 4, 0.0, 2), Side::Right, 100_000);
    pressed.bytes[2] = 2; // A
    assert!(
        decoder
            .decode(&pressed)
            .unwrap()
            .controls
            .buttons
            .contains(&Button::A)
    );
    let mut released = report(&compact(104, 4, 0.004, 2), Side::Right, 105_000);
    released.bytes[15] = 40; // pattern0 cannot declare a 40-byte section
    let broken = decoder.decode(&released).unwrap();
    assert!(broken.controls.buttons.is_empty());
    assert!(matches!(
        broken.motion_error,
        Some(MotionError::LengthMismatch { .. })
    ));
    let recovered = decoder
        .decode(&report(&compact(108, 4, 0.008, 2), Side::Right, 110_000))
        .unwrap()
        .motion
        .unwrap();
    let sample = &recovered.samples[0];
    assert!(sample.recovered_gap);
    assert_eq!(sample.effective_gyro_interval_ticks, 8);
    assert_eq!(sample.encoded_gyro_interval_ticks, 4);
    assert_eq!(sample.accel_interval_ticks, 4);
    near(sample.angular_velocity_rad_s.unwrap()[2], 0.8, 1e-5);
}

#[test]
fn duplicate_reordered_and_long_gap_samples_do_not_invent_motion() {
    let mut decoder = Decoder::default();
    decoder
        .decode(&report(&compact(100, 4, 0.0, 2), Side::Right, 100_000))
        .unwrap();
    for tick in [100, 99] {
        let result = decoder
            .decode(&report(&compact(tick, 4, 0.0, 2), Side::Right, 101_000))
            .unwrap();
        assert!(result.motion.is_none());
        assert!(matches!(
            result.motion_error,
            Some(MotionError::DuplicateOrReorderedTick { .. })
        ));
    }
    let next = decoder
        .decode(&report(&compact(104, 4, 0.004, 2), Side::Right, 105_000))
        .unwrap()
        .motion
        .unwrap();
    assert!(!next.samples[0].recovered_gap);
    let restarted = decoder
        .decode(&report(&compact(108, 4, 0.0, 2), Side::Right, 3_000_000))
        .unwrap()
        .motion
        .unwrap();
    assert!(!restarted.samples[0].gyro_valid);
    assert_eq!(restarted.samples[0].angular_velocity_rad_s, None);
    assert_eq!(restarted.samples[0].tick_epoch, 1);
    let backwards = decoder
        .decode(&report(&compact(112, 4, 0.0, 2), Side::Right, 2_000_000))
        .unwrap()
        .motion
        .unwrap();
    assert!(!backwards.samples[0].gyro_valid);
    assert_eq!(backwards.samples[0].tick_epoch, 2);
}

#[test]
fn zero_length_motion_resets_only_motion_history_and_reseeds_gyro() {
    for side in [Side::Left, Side::Right] {
        let mut decoder = Decoder::default();
        decoder
            .decode(&report(&compact(100, 4, 0.0, 2), side, 100_000))
            .unwrap();
        let mut before = report(&compact(104, 4, 0.004, 2), side, 105_000);
        before.bytes[2] = 1; // a held button must still be released at the boundary
        let before = decoder.decode(&before).unwrap();
        assert!(!before.controls.buttons.is_empty());
        let previous = &before.motion.as_ref().unwrap().samples[0];
        near(previous.angular_velocity_rad_s.unwrap()[2], 0.8, 1e-5);

        let mut boundary = report(&[], side, 107_000);
        boundary.bytes[0] = 0xa5;
        boundary.bytes[4] = 0x73;
        boundary.bytes[62] = 0xb6;
        let decoded = decoder.decode(&boundary).unwrap();
        assert!(decoded.controls.buttons.is_empty());
        assert_eq!(decoded.controls.controller_id, boundary.controller_id);
        assert_eq!(decoded.controls.side, side);
        assert_eq!(decoded.adapter_id, boundary.adapter_id);
        assert_eq!(decoded.session_id, before.session_id);
        assert_eq!(decoded.sequence, before.sequence + 1);
        assert_eq!(decoded.packet_counter, 0xa5);
        assert_eq!(decoded.raw_bytes, boundary.bytes);
        let start = if side == Side::Left { 15 } else { 16 };
        assert_eq!(decoded.raw_gatt_header, boundary.bytes[..start]);
        assert_eq!(decoded.raw_post_motion_tail, boundary.bytes[start..]);
        assert_eq!(decoded.declared_motion_length, 0);
        assert!(decoded.motion.is_none());
        assert!(decoded.motion_error.is_none());

        let mut foreign = boundary.clone();
        foreign.controller_id = ControllerId("different-synthetic-controller".into());
        assert!(matches!(
            decoder.decode(&foreign),
            Err(DecodeError::SessionIdentityChanged)
        ));

        // A deliberately unrelated orientation and host-clock anchor must not
        // be compared with the pre-boundary state. The host gap is below 2 s,
        // so only the length-zero boundary can cause this reseed.
        let reseeded = decoder
            .decode(&report(&compact(108, 4, 1.0, 2), side, 300_000))
            .unwrap();
        assert_eq!(reseeded.session_id, before.session_id);
        assert_eq!(reseeded.sequence, decoded.sequence + 1);
        let seed = &reseeded.motion.as_ref().unwrap().samples[0];
        assert!(!seed.gyro_valid);
        assert_eq!(seed.rotation_delta_rad, None);
        assert_eq!(seed.angular_velocity_rad_s, None);
        assert_eq!(seed.calibrated_angular_velocity_rad_s, None);
        assert_eq!(seed.tick_epoch, previous.tick_epoch + 1);
        assert_eq!(seed.sample_time_host_micros, Some(300_000.0));

        let next = decoder
            .decode(&report(&compact(112, 4, 1.004, 2), side, 305_000))
            .unwrap()
            .motion
            .unwrap();
        assert!(next.samples[0].gyro_valid);
        assert!(!next.samples[0].recovered_gap);
        assert_eq!(next.samples[0].tick_epoch, seed.tick_epoch);
        near(next.samples[0].rotation_delta_rad.unwrap()[2], 0.004, 1e-7);
        near(
            next.samples[0].angular_velocity_rad_s.unwrap()[2],
            0.8, // 0.004 rad / (4 ticks / 800 Hz)
            1e-5,
        );
    }
}

#[test]
fn zero_duration_motion_retains_history_epoch_and_rate() {
    for side in [Side::Left, Side::Right] {
        let mut decoder = Decoder::default();
        let before = decoder
            .decode(&report(&compact(100, 4, 0.0, 2), side, 100_000))
            .unwrap()
            .motion
            .unwrap();
        // A complete four-byte header with end_tick=100 and duration=0 is a
        // no-new-sample observation, not an absent motion section.
        let no_new = decoder
            .decode(&report(&[100, 0, 0, 15], side, 101_000))
            .unwrap()
            .motion
            .unwrap();
        assert_eq!(no_new.header.end_tick, 100);
        assert_eq!(no_new.header.duration_ticks, 0);
        assert!(no_new.samples.is_empty());
        assert_eq!(no_new.density, None);
        let next = decoder
            .decode(&report(&compact(104, 4, 0.004, 2), side, 107_000))
            .unwrap()
            .motion
            .unwrap();
        let sample = &next.samples[0];
        assert!(sample.gyro_valid);
        assert!(!sample.recovered_gap);
        assert_eq!(sample.tick_epoch, before.samples[0].tick_epoch);
        assert_eq!(sample.encoded_gyro_interval_ticks, 4);
        assert_eq!(sample.effective_gyro_interval_ticks, 4);
        // Later arrival must not replace the pre-existing minimum-arrival clock.
        assert_eq!(sample.sample_time_host_micros, Some(105_000.0));
        near(sample.rotation_delta_rad.unwrap()[2], 0.004, 1e-7);
        near(sample.angular_velocity_rad_s.unwrap()[2], 0.8, 1e-5);
    }
}

#[test]
fn unknown_bytes_and_raw_scalar_are_preserved_without_temperature_conversion() {
    let mut raw = report(&compact(100, 4, 0.0, 2), Side::Right, 100_000);
    raw.bytes[1] = 0x91;
    raw.bytes[4] = 0x73;
    raw.bytes[8] = 0x52;
    raw.bytes[14] = 0x33;
    raw.bytes[62] = 0xa7;
    let decoded = Decoder::default().decode(&raw).unwrap();
    assert_eq!(decoded.raw_bytes, raw.bytes);
    assert_eq!(decoded.raw_gatt_header[14], 0x33);
    assert_eq!(decoded.raw_post_motion_tail.last(), Some(&0xa7));
    assert_eq!(
        decoded.motion.as_ref().unwrap().scalar_candidate_raw,
        Some(0x1234)
    );
    assert_eq!(decoded.motion.unwrap().observed_ticks_per_host_second, None);
}

#[test]
fn configuration_requires_captured_version_and_preserves_unknown_configuration_bytes() {
    let mut response = vec![0; 29];
    response[0] = 1;
    response[1..5].copy_from_slice(&800u32.to_le_bytes());
    response[5..13].copy_from_slice(&[9, 8, 7, 6, 5, 4, 3, 2]);
    for (offset, value) in [
        (13, 78.4532f32),
        (17, 34.906585),
        (21, 19.6133),
        (25, 8.726646),
    ] {
        response[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let config = MotionConfig::parse_response(&response).unwrap();
    assert_eq!(config.origin, ConfigurationOrigin::ControllerResponseV1);
    assert_eq!(config.raw_response, Some(response.clone()));
    assert_eq!(config.codec_frequency_hz, 800.0);
    for length in 0..29 {
        assert!(MotionConfig::parse_response(&response[..length]).is_err());
    }
    response[0] = 2;
    assert!(MotionConfig::parse_response(&response).is_err());
    for bad in [0.0, -1.0, f64::INFINITY, f64::NAN] {
        let config = MotionConfig {
            dense_angular_velocity_range_rad_s: bad,
            ..MotionConfig::default()
        };
        assert!(Decoder::new(config).is_err());
    }
    let config = MotionConfig {
        dense_acceleration_range_m_s2: 100.0,
        ..MotionConfig::default()
    };
    assert!(Decoder::new(config).is_err());
}

#[test]
fn fixed_bias_is_applied_once_and_never_learned_from_low_speed_motion() {
    let mut decoder = Decoder::default();
    decoder
        .set_bias(BiasCalibration {
            radians_per_second: [0.0, 0.0, 0.1],
            origin: BiasOrigin::ExplicitRestCalibration,
        })
        .unwrap();
    decoder
        .decode(&report(&compact(100, 4, 0.0, 2), Side::Right, 100_000))
        .unwrap();
    for index in 1..=1000 {
        let frame = decoder
            .decode(&report(
                &compact((100 + index * 4) & 4095, 4, f64::from(index) * 0.004, 2),
                Side::Right,
                100_000 + u64::from(index) * 5_000,
            ))
            .unwrap()
            .motion
            .unwrap();
        near(
            frame.samples[0].angular_velocity_rad_s.unwrap()[2],
            0.8,
            1e-5,
        );
        near(
            frame.samples[0].calibrated_angular_velocity_rad_s.unwrap()[2],
            0.7,
            1e-5,
        );
        assert_eq!(frame.bias.radians_per_second, [0.0, 0.0, 0.1]);
    }
    assert!(
        decoder
            .set_bias(BiasCalibration {
                radians_per_second: [0.1, 0.0, 0.0],
                origin: BiasOrigin::None
            })
            .is_err()
    );
}

#[test]
fn session_identity_isolated_and_reset_reseeds_orientation() {
    let mut decoder = Decoder::default();
    let a = report(&compact(100, 4, 0.0, 2), Side::Right, 100_000);
    decoder.decode(&a).unwrap();
    let mut b = a.clone();
    b.controller_id = ControllerId("another-synthetic-controller".into());
    assert!(matches!(
        decoder.decode(&b),
        Err(DecodeError::SessionIdentityChanged)
    ));
    decoder.reset();
    let fresh = decoder.decode(&b).unwrap();
    assert_eq!(fresh.session_id, 1);
    assert_eq!(fresh.sequence, 0);
    assert!(!fresh.motion.unwrap().samples[0].gyro_valid);
}

#[test]
fn hostile_motion_lengths_are_explicit_errors_without_losing_controls() {
    for length in 1..=255 {
        let mut raw = report(&[], Side::Right, 0);
        raw.bytes[15] = length;
        let decoded = Decoder::default().decode(&raw).unwrap();
        assert!(decoded.controls.buttons.is_empty());
        if length == 4 {
            assert!(decoded.motion_error.is_none());
        } else {
            assert!(decoded.motion_error.is_some());
        }
    }
    for pattern in 1..=3 {
        let mut bytes = [0u8; 40];
        bytes[1] = 0x10; // duration 1 cannot carry two or three samples
        bytes[3] = pattern;
        assert!(matches!(
            parse_header(&bytes),
            Err(MotionError::DurationTooShort { .. })
        ));
    }
}

#[test]
fn public_native_patterns_match_stationary_reference_ranges() {
    let fixtures: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/public-native-vectors.json")).unwrap();
    for vector in fixtures["vectors"].as_array().unwrap() {
        let hex = vector["payload_hex"].as_str().unwrap();
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let frame = Decoder::default()
            .decode(&report(&bytes, Side::Right, 1_000_000))
            .unwrap()
            .motion
            .unwrap();
        assert_eq!(
            frame.header.pattern,
            vector["pattern"].as_u64().unwrap() as u8
        );
        let expected = &vector["expected"];
        assert_eq!(
            frame.header.end_tick,
            expected["header"]["end_tick"].as_u64().unwrap() as u16
        );
        assert_eq!(
            frame.samples.len(),
            expected["samples"].as_array().unwrap().len()
        );
        for (sample, reference) in frame
            .samples
            .iter()
            .zip(expected["samples"].as_array().unwrap())
        {
            assert_eq!(
                sample.end_tick,
                reference["end_tick"].as_u64().unwrap() as u16
            );
            assert_eq!(
                sample.effective_gyro_interval_ticks,
                reference["duration_ticks"].as_u64().unwrap() as u16
            );
            for axis in 0..3 {
                near(
                    sample.acceleration_m_s2[axis],
                    reference["acceleration_m_s2"][axis].as_f64().unwrap(),
                    1e-11,
                );
                if sample.gyro_valid {
                    near(
                        sample.angular_velocity_rad_s.unwrap()[axis],
                        reference["angular_velocity_rad_s"][axis].as_f64().unwrap(),
                        1e-11,
                    );
                }
            }
            for axis in 0..4 {
                near(
                    sample.wire_orientation_wxyz[axis],
                    reference["orientation_wxyz"][axis].as_f64().unwrap(),
                    1e-12,
                );
            }
        }
    }
}

#[test]
fn sparse_history_intervals_are_not_evenly_spaced_and_spare_bit_is_retained() {
    let frame = Decoder::default()
        .decode(&report(&sparse_pattern3(), Side::Right, 1_000_000))
        .unwrap()
        .motion
        .unwrap();
    // Hand-derived retained ticks: 304 and 416 are on the older 16-tick grid;
    // the newest tick is 500. Equal 100-tick subdivision would be incorrect.
    assert_eq!(
        frame.samples.iter().map(|s| s.end_tick).collect::<Vec<_>>(),
        [304, 416, 500]
    );
    assert_eq!(
        frame
            .samples
            .iter()
            .map(|s| s.encoded_gyro_interval_ticks)
            .collect::<Vec<_>>(),
        [104, 112, 84]
    );
    assert_eq!(frame.trailing_bit_count, 1);
    assert_eq!(frame.trailing_bits_raw, 1);
    assert_eq!(frame.scalar_candidate_raw, None);
    for sample in &frame.samples {
        near(sample.acceleration_m_s2[2], 9.80665, 1e-12);
        if sample.gyro_valid {
            assert_eq!(sample.angular_velocity_rad_s, Some([0.0; 3]));
        }
    }
}

#[test]
fn samples_before_host_origin_are_unavailable_instead_of_unsigned_wrapping() {
    let frame = Decoder::default()
        .decode(&report(&sparse_pattern3(), Side::Right, 0))
        .unwrap()
        .motion
        .unwrap();
    assert_eq!(frame.samples[0].sample_time_host_micros, None);
    assert_eq!(frame.samples[1].sample_time_host_micros, None);
    assert_eq!(frame.samples[2].sample_time_host_micros, Some(0.0));
    assert!(frame.samples[1].gyro_valid);
    assert!(frame.samples[2].gyro_valid);
}

#[test]
fn long_recovered_interval_marks_alias_risk_and_keeps_short_accel_support() {
    let mut decoder = Decoder::default();
    decoder
        .decode(&report(&compact(100, 4, 0.0, 2), Side::Right, 100_000))
        .unwrap();
    let frame = decoder
        .decode(&report(&compact(260, 4, 0.16, 2), Side::Right, 300_000))
        .unwrap()
        .motion
        .unwrap();
    let sample = &frame.samples[0];
    assert!(sample.recovered_gap && sample.interval_aliased_possible);
    assert_eq!(sample.effective_gyro_interval_ticks, 160);
    assert_eq!(sample.accel_interval_ticks, 4);
    near(sample.angular_velocity_rad_s.unwrap()[2], 0.8, 1e-5);
}

fn p0_wire(tick: u16, code: [u32; 4]) -> Vec<u8> {
    let mut bytes = vec![0; 30];
    let mut position = 0;
    put(&mut bytes, &mut position, u64::from(tick), 12);
    put(&mut bytes, &mut position, 1, 12);
    put(&mut bytes, &mut position, 12, 8);
    for (value, width) in code.into_iter().zip([2, 32, 31, 31]) {
        put(&mut bytes, &mut position, u64::from(value), width);
    }
    bytes
}

#[test]
fn p0_cyclic_matches_documented_code_without_overwriting_wire_motion() {
    // Integrated 03, synthetic regression. The competing normalization
    // hypothesis produces a different low bit in the third ratio (−128).
    let start = [0.8, -0.6, 0.0, 0.0];
    let counts = [1370, -2541, 487];
    let first = [0, 1 << 29, 1 << 30, 1 << 30];
    let last = [0, 539_926_272, 1_072_188_992, 1_075_449_600];
    let mut model = jc2_codec::P0State::new(start).unwrap();
    assert_eq!(model.code(), Some(first));
    model.step(counts);
    assert_eq!(model.code(), Some(last));

    let mut regular = Decoder::default();
    let mut analyst = Decoder::default();
    analyst.set_p0_analysis(true);
    let seed = report(&p0_wire(4095, first), Side::Right, 4000);
    for decoder in [&mut regular, &mut analyst] {
        assert!(
            decoder
                .decode(&seed)
                .unwrap()
                .motion
                .unwrap()
                .p0_analysis
                .is_none()
        );
    }
    let end = report(&p0_wire(0, last), Side::Right, 5250);
    let expected = regular.decode(&end).unwrap().motion.unwrap();
    let mut observed = analyst.decode(&end).unwrap().motion.unwrap();
    let result = observed.p0_analysis.take().unwrap();
    assert!(result.matched);
    assert_eq!(result.counts_candidate, Some(counts));
    let mut witness = jc2_codec::P0State::new(result.starting_state_wxyz.unwrap()).unwrap();
    assert_eq!(witness.code(), Some(first));
    witness.step(counts);
    assert_eq!(witness.code(), Some(last));
    assert_eq!(observed, expected);
}

#[test]
fn p0_analysis_respects_history_and_configuration_boundaries() {
    let right = |tick, host| report(&compact(tick, 1, 0.0, 0), Side::Right, host);
    let mut decoder = Decoder::default();
    decoder.set_p0_analysis(true);
    let check = |decoder: &mut Decoder, packet: &RawReport| {
        decoder.decode(packet).unwrap().motion.unwrap().p0_analysis
    };
    assert!(check(&mut decoder, &right(7, 10)).is_none());
    assert!(check(&mut decoder, &right(9, 20)).is_none()); // missing tick
    assert!(check(&mut decoder, &right(10, 30)).unwrap().matched);
    assert!(check(&mut decoder, &right(11, 2_100_000)).is_none()); // host gap
    decoder
        .decode(&report(&[], Side::Right, 2_100_010))
        .unwrap();
    assert!(check(&mut decoder, &right(12, 2_100_020)).is_none());
    assert!(
        check(
            &mut decoder,
            &report(&[12, 0, 0, 12], Side::Right, 2_100_021)
        )
        .is_none()
    );
    assert!(check(&mut decoder, &right(13, 2_100_030)).unwrap().matched);
    decoder.set_config(MotionConfig::default()).unwrap();
    assert!(check(&mut decoder, &right(14, 2_100_040)).is_none());

    let mut data = [0; 29];
    data[0] = 1;
    data[1..5].copy_from_slice(&960u32.to_le_bytes());
    for offset in [13, 17, 21, 25] {
        data[offset..offset + 4].copy_from_slice(&10f32.to_le_bytes());
    }
    decoder
        .set_config(MotionConfig::parse_response(&data).unwrap())
        .unwrap();
    assert!(check(&mut decoder, &right(15, 2_100_050)).is_none());
    assert!(check(&mut decoder, &right(16, 2_100_060)).is_none());
    decoder.reset_motion_history();
    assert_eq!(decoder.config().codec_frequency_hz, 960.0);
    decoder.reset();
    assert_eq!(decoder.config(), &MotionConfig::default());
    for tick in [17, 18] {
        assert!(
            check(
                &mut decoder,
                &report(&compact(tick, 1, 0.0, 0), Side::Left, 2_100_100)
            )
            .is_none()
        );
    }
}

#[test]
fn acceleration_start_orientation_tracks_only_known_intervals() {
    let mut decoder = Decoder::default();
    let frame = decoder
        .decode(&report(&mixed(1), Side::Left, 100_000))
        .unwrap()
        .motion
        .unwrap();
    assert_eq!(frame.samples[0].accel_start_orientation_wxyz, None);
    assert_eq!(
        frame.samples[1].accel_start_orientation_wxyz,
        Some([1.0, 0.0, 0.0, 0.0])
    );
    let next = decoder
        .decode(&report(&compact(10, 2, 0.01, 2), Side::Left, 102_500))
        .unwrap()
        .motion
        .unwrap();
    assert_eq!(
        next.samples[0].accel_start_orientation_wxyz,
        Some(frame.samples[1].wire_orientation_wxyz)
    );
    let gap = decoder
        .decode(&report(&compact(15, 2, 0.02, 2), Side::Left, 108_750))
        .unwrap()
        .motion
        .unwrap();
    assert!(gap.samples[0].recovered_gap);
    assert_eq!(gap.samples[0].accel_start_orientation_wxyz, None);
}

#[test]
fn p0_search_distinguishes_exhaustion_from_a_budget_limit() {
    // A binary32 ratio close to one cannot encode an odd integer near 2^31.
    // The ordinary wire decoder must still preserve it. Identity has many
    // possible starting states near zero, the odd starting code has none.
    let identity = [0, 1 << 31, 1 << 30, 1 << 30];
    let impossible = [0, (1 << 31) + 1, 1 << 30, 1 << 30];
    let mut decoder = Decoder::default();
    decoder.set_p0_analysis(true);
    let mut decode = |tick, code| {
        decoder
            .decode(&report(
                &p0_wire(tick, code),
                Side::Right,
                u64::from(tick) * 1250,
            ))
            .unwrap()
            .motion
            .unwrap()
    };
    decode(1, identity);
    let capped = decode(2, impossible);
    assert!(capped.samples[0].gyro_valid);
    let capped = capped.p0_analysis.unwrap();
    assert!(!capped.matched && !capped.search_complete);
    assert_eq!(capped.states_tested, 8192);
    assert!(capped.starting_state_wxyz.is_none());
    let exhausted = decode(3, identity).p0_analysis.unwrap();
    assert!(!exhausted.matched && exhausted.search_complete);
    assert_eq!(exhausted.states_tested, 0);
    assert!(exhausted.starting_state_wxyz.is_none());
}

#[test]
fn p0_state_keeps_binary32_history_and_matches_selector_changes() {
    // Independent synthetic calculations use libm fmaf and explicit binary32
    // conversions after each operation in the Integrated 03 pseudocode.
    let mut model = jc2_codec::P0State::new([0.8, -0.6, 0.0, 0.0]).unwrap();
    for n in [
        [1370, -2541, 487],
        [0, 0, 0],
        [32767, -32768, -17],
        [-27, 384, 521],
    ] {
        model.step(n);
    }
    assert_eq!(
        model.code(),
        Some([0, 611_747_712, 1_049_746_496, 1_092_862_592])
    );
    assert!(jc2_codec::P0State::new([0.0; 4]).is_none());
    assert!(jc2_codec::P0State::new([f32::NAN; 4]).is_none());
    let cases = [
        (
            [0, 698076032, 26788544, 2076775936],
            [2, 174580352, 10917632, 1811180160],
            [-26111, -6111, -5132],
        ),
        (
            [1, 424476288, 16242880, 57103616],
            [3, 4204162560, 21504896, 1932026624],
            [6321, -19871, 7130],
        ),
        (
            [2, 82154240, 1930062976, 77102144],
            [3, 418751232, 2075901312, 23184320],
            [26972, 2551, -21135],
        ),
        (
            [3, 3155745024, 1754856448, 37697216],
            [2, 10750592, 554616896, 352501376],
            [-17978, -25056, -17317],
        ),
    ];
    let mut decoder = Decoder::default();
    decoder.set_p0_analysis(true);
    for (first, last, n) in cases {
        decoder.reset();
        decoder
            .decode(&report(&p0_wire(0, first), Side::Right, 0))
            .unwrap();
        let result = decoder
            .decode(&report(&p0_wire(1, last), Side::Right, 1250))
            .unwrap()
            .motion
            .unwrap()
            .p0_analysis
            .unwrap();
        assert!(result.matched);
        assert_eq!(result.counts_candidate, Some(n));
    }
}

#[test]
fn integrated_examples_keep_optical_extremes_and_partition_threshold() {
    for side in [Side::Left, Side::Right] {
        for (x, y, scalar) in [(341i16, -197i16, 254), (-239, -116, 255)] {
            let mut raw = report(&[], side, 0);
            raw.bytes[9..11].copy_from_slice(&x.to_le_bytes());
            raw.bytes[11..13].copy_from_slice(&y.to_le_bytes());
            raw.bytes[13] = scalar;
            let o = Decoder::default()
                .decode(&raw)
                .unwrap()
                .controls
                .optical
                .unwrap();
            assert_eq!((o.dx, o.dy, o.surface), (x, y, scalar));
        }
        for (duration, end, expected) in [(29u32, 2u32, [10, 10, 9]), (30, 3, [11, 10, 9])] {
            let mut payload = sparse_pattern3();
            payload[..4].copy_from_slice(&(end | duration << 12 | 15 << 24).to_le_bytes());
            let frame = Decoder::default()
                .decode(&report(&payload, side, 500_000))
                .unwrap()
                .motion
                .unwrap();
            assert_eq!(
                frame
                    .samples
                    .iter()
                    .map(|s| s.encoded_gyro_interval_ticks)
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }
}

#[test]
fn p0_witness_carries_its_own_configuration_origin() {
    let mut data = [0; 29];
    data[0] = 1;
    data[1..5].copy_from_slice(&800u32.to_le_bytes());
    for offset in [13, 17, 21, 25] {
        data[offset..offset + 4].copy_from_slice(&10f32.to_le_bytes());
    }
    for config in [
        MotionConfig::default(),
        MotionConfig::parse_response(&data).unwrap(),
    ] {
        let expected = config.origin;
        let mut decoder = Decoder::new(config).unwrap();
        decoder.set_p0_analysis(true);
        let input = |tick| {
            report(
                &compact(tick, 1, 0.0, 0),
                Side::Right,
                u64::from(tick) * 1250,
            )
        };
        decoder.decode(&input(3)).unwrap();
        let result = decoder
            .decode(&input(4))
            .unwrap()
            .motion
            .unwrap()
            .p0_analysis
            .unwrap();
        decoder.reset();
        assert_eq!(result.configuration_origin, expected);
        assert!(result.matched);
    }
}

#[test]
fn steam_scale_preserves_fraction_clips_and_subtracts_bias_once() {
    let mut decoder = Decoder::default();
    let still = |tick| {
        report(
            &compact(tick, 1, 0.0, 2),
            Side::Right,
            u64::from(tick) * 1250,
        )
    };
    decoder.decode(&still(1)).unwrap();
    // A known nonzero correction on a stationary input isolates the sign,
    // axis order, and exactly one subtraction from the scaled conversion.
    for (tick, bias_deg_s, expected) in [
        (2, [-500.0f64, 500.0, 0.0], [8191.75, -8192.0, 0.0]),
        (3, [2000.0, 0.0, -2000.0], [-32768.0, 0.0, 32767.0]),
        (4, [0.0, -2200.0, 2300.0], [0.0, 32767.0, -32768.0]),
    ] {
        decoder
            .set_bias(BiasCalibration {
                origin: BiasOrigin::UserSupplied,
                radians_per_second: bias_deg_s.map(f64::to_radians),
            })
            .unwrap();
        let frame = decoder.decode(&still(tick)).unwrap().motion.unwrap();
        let sample = &frame.samples[0];
        assert_eq!(sample.angular_velocity_rad_s, Some([0.0; 3]));
        assert_eq!(sample.steam_rot_vel_device_xyz(), Some(expected));
    }
}

#[test]
fn steam_scale_omits_invalid_gap_and_aliased_intervals() {
    let mut decoder = Decoder::default();
    let mut read = |tick, duration| {
        decoder
            .decode(&report(
                &compact(tick, duration, 0.0, 2),
                Side::Left,
                u64::from(tick) * 1250,
            ))
            .unwrap()
            .motion
            .unwrap()
            .samples
            .remove(0)
    };
    let seed = read(1, 1);
    assert!(!seed.gyro_valid);
    assert_eq!(seed.steam_rot_vel_device_xyz(), None);
    let gap = read(3, 1);
    assert!(gap.gyro_valid && gap.recovered_gap && !gap.interval_aliased_possible);
    assert_eq!(gap.steam_rot_vel_device_xyz(), None);
    let aliased = read(103, 100);
    assert!(aliased.gyro_valid && !aliased.recovered_gap && aliased.interval_aliased_possible);
    assert_eq!(aliased.steam_rot_vel_device_xyz(), None);
    let mut valid = read(104, 1);
    assert_eq!(valid.steam_rot_vel_device_xyz(), Some([0.0; 3]));
    valid.calibrated_angular_velocity_rad_s = Some([0.0, f64::NAN, 0.0]);
    assert_eq!(valid.steam_rot_vel_device_xyz(), None);
}

#[test]
fn offline_p0_extends_the_budget_without_changing_motion() {
    // Independent synthetic binary32/libm fmaf step from the normalized
    // (0.9999586, 0.0041273315, 0.0070692278, 0.003978291) starting state.
    let a = [0, 2156347392, 1081332608, 1078013696];
    let b = [0, 2173573888, 1067960768, 1068568000];
    let pair = |analyze| {
        let mut decoder = Decoder::default();
        decoder.set_p0_analysis(analyze);
        decoder
            .decode(&report(&p0_wire(1, a), Side::Right, 1250))
            .unwrap();
        decoder
            .decode(&report(&p0_wire(2, b), Side::Right, 2500))
            .unwrap()
            .motion
            .unwrap()
    };
    let mut result = pair(true);
    let comparison = result.p0_analysis.take().unwrap();
    assert!(comparison.matched && comparison.states_tested > 4096);
    assert_eq!(comparison.counts_candidate, Some([12078, -18824, -13062]));
    assert_eq!(result, pair(false));
}

#[test]
fn rest_duration_weighting_beats_sample_mean_on_known_variable_intervals() {
    // Alternating 1 and 3 ticks have opposite angle noise, so the true
    // time-weighted noise is zero. The RC4 sample mean overweights short ticks.
    let mut decoder = Decoder::default();
    decoder
        .set_bias(BiasCalibration {
            radians_per_second: [0.0, 0.0, 0.02],
            origin: BiasOrigin::ExplicitRestCalibration,
        })
        .unwrap();
    let mut rest = jc2_codec::RestWindow::default();
    decoder
        .decode(&report(&compact(0, 1, 0.0, 2), Side::Right, 0))
        .unwrap();
    let mut ticks = 0;
    let mut sum = 0.0;
    let bias = 0.01;
    for i in 0..1200 {
        let count = if i % 2 == 0 { 1 } else { 3 };
        ticks += count;
        let angle = f64::from(ticks) * bias / 800.0 + if count == 1 { 0.000002 } else { 0.0 };
        let frame = decoder
            .decode(&report(
                &compact(ticks, count, angle, 2),
                Side::Right,
                u64::from(ticks) * 1250,
            ))
            .unwrap()
            .motion
            .unwrap();
        let sample = &frame.samples[0];
        rest.push(sample);
        sum += sample.angular_velocity_rad_s.unwrap()[2];
        if ticks == 1600 {
            assert!(rest.estimate().is_none());
            assert!(rest.automatic([0.0, 0.0, bias]).is_none());
        }
    }
    assert!((sum / 1200.0 - bias).abs() > 0.0005);
    let estimate = rest.estimate().unwrap();
    near(estimate[2], bias, 1e-9);
    assert_eq!(rest.automatic([0.0, 0.0, bias]), Some(estimate));
    assert_eq!(decoder.bias().radians_per_second, [0.0, 0.0, 0.02]);
    decoder
        .set_bias(BiasCalibration {
            radians_per_second: estimate,
            origin: BiasOrigin::AutomaticRestCalibration,
        })
        .unwrap();
    // A held-out half degree per second after calibration must survive.
    let turn = 0.5_f64.to_radians();
    let frame = decoder
        .decode(&report(
            &compact(2404, 4, 3.0 * bias + 0.005 * (bias + turn), 2),
            Side::Right,
            3_005_000,
        ))
        .unwrap()
        .motion
        .unwrap();
    near(
        frame.samples[0].calibrated_angular_velocity_rad_s.unwrap()[2],
        turn,
        5e-7,
    );
    assert_eq!(frame.bias.origin, BiasOrigin::AutomaticRestCalibration);
}

#[test]
fn automatic_rest_rejects_slow_yaw_and_windows_cannot_bridge_gaps() {
    let mut decoder = Decoder::default();
    decoder
        .decode(&report(&compact(0, 1, 0.0, 2), Side::Right, 0))
        .unwrap();
    let mut sample = decoder
        .decode(&report(&compact(4, 4, 0.0, 2), Side::Right, 5_000))
        .unwrap()
        .motion
        .unwrap()
        .samples
        .remove(0);
    let mut rest = jc2_codec::RestWindow::default();
    let mut wobble = rest.clone();
    let mut yaw = rest.clone();
    let mut compressed = rest.clone();
    let mut epoch = rest.clone();
    for i in 1..=600 {
        sample.arrival_time_host_micros = i * 5000;
        sample.unwrapped_end_tick = i * 4;
        sample.end_tick = (i * 4) as u16;
        rest.push(&sample);
        let mut changed = sample.clone();
        changed.angular_velocity_rad_s = Some([0., 0., 0.5_f64.to_radians()]);
        yaw.push(&changed);
        changed = sample.clone();
        changed.acceleration_m_s2[0] = if i % 2 == 0 { 0.2 } else { -0.2 };
        wobble.push(&changed);
        changed = sample.clone();
        changed.arrival_time_host_micros = 42;
        compressed.push(&changed);
        changed = sample.clone();
        changed.tick_epoch = i / 300;
        epoch.push(&changed);
    }
    assert_eq!(rest.automatic([0.0; 3]), Some([0.0; 3]));
    assert!(rest.automatic([f64::NAN; 3]).is_none());
    assert!(yaw.automatic([0.0; 3]).is_none());
    assert!(wobble.estimate().is_none());
    assert!(compressed.estimate().is_none());
    assert!(epoch.estimate().is_none());
    for case in 0..6 {
        let mut changed = sample.clone();
        changed.unwrapped_end_tick += 4;
        match case {
            0 => changed.gyro_valid = false,
            1 => changed.recovered_gap = true,
            2 => changed.interval_aliased_possible = true,
            3 => changed.unwrapped_end_tick += 1,
            4 => changed.acceleration_m_s2 = [0.; 3],
            _ => changed.angular_velocity_rad_s = Some([f64::NAN; 3]),
        }
        let mut interrupted = rest.clone();
        interrupted.push(&changed);
        assert!(interrupted.estimate().is_none());
    }
}
