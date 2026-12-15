// SPDX-License-Identifier: GPL-3.0-only
//! Offline conformance probe. Input: sequence, monotonic microseconds, payload hex.
//! RESET starts a new decoder session. This program never accesses a device.

use std::io::{self, BufRead};

use jc2_codec::{Decoder, MotionConfig, parse_header};
use jc2_core::{AdapterId, ControllerId, RawReport, ReportFormat, Side};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = MotionConfig::default();
    let mut args = std::env::args().skip(1);
    let mut analyze_p0 = false;
    let mut steam_scale = false;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--sensor-hz" => {
                config.codec_frequency_hz = args.next().ok_or("missing HZ")?.parse()?
            }
            "--analyze-p0" => analyze_p0 = true,
            "--steam-scale" => steam_scale = true,
            _ => {
                return Err(
                    "usage: decode_motion [--sensor-hz HZ] [--analyze-p0] [--steam-scale]".into(),
                );
            }
        }
    }
    let frequency = config.codec_frequency_hz;
    let mut decoder = Decoder::new(config)?;
    decoder.set_p0_analysis(analyze_p0);
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.trim() == "RESET" {
            decoder.reset();
            println!("{}", json!({"decode_status":"reset"}));
            continue;
        }
        match decode_line(&line, &mut decoder, frequency, steam_scale) {
            Ok(result) => println!("{result}"),
            Err(error) => println!(
                "{}",
                json!({"decode_status":"wrapper_input_error", "message":error})
            ),
        }
    }
    Ok(())
}

fn decode_line(
    line: &str,
    decoder: &mut Decoder,
    frequency: f64,
    steam_scale: bool,
) -> Result<Value, String> {
    let mut parts = line.split_whitespace();
    let sequence: u64 = parts
        .next()
        .ok_or("missing sequence")?
        .parse()
        .map_err(|_| "invalid sequence")?;
    let time: u64 = parts
        .next()
        .ok_or("missing time")?
        .parse()
        .map_err(|_| "invalid time")?;
    let hex = parts.next().ok_or("missing hex")?;
    if parts.next().is_some() {
        return Err("unexpected input fields".into());
    }
    let payload = if hex == "-" {
        Vec::new()
    } else {
        if hex.len() % 2 != 0 || !hex.is_ascii() {
            return Err("hex needs whole ASCII bytes".into());
        }
        (0..hex.len())
            .step_by(2)
            .map(|index| {
                u8::from_str_radix(&hex[index..index + 2], 16).map_err(|_| "invalid hex".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    if payload.len() > 47 {
        return Err("payload exceeds the GATT envelope".into());
    }
    let mut bytes = vec![0; 63];
    bytes[15] = payload.len() as u8;
    bytes[16..16 + payload.len()].copy_from_slice(&payload);
    let raw = RawReport {
        adapter_id: AdapterId("offline-probe".into()),
        controller_id: ControllerId("offline-probe".into()),
        side: Side::Right,
        format: ReportFormat::RawGatt,
        received_micros: time,
        bytes,
    };
    let decoded = decoder.decode(&raw).map_err(|error| error.to_string())?;
    let header = parse_header(&payload).ok().map(|header| {
        json!({
            "end_tick":header.end_tick, "duration_ticks":header.duration_ticks,
            "pattern":header.pattern, "flags":header.flags,
            "encoded_sample_count":header.sample_count, "declared_bytes":header.encoded_bytes,
        })
    });
    let samples: Vec<Value> = decoded
        .motion
        .iter()
        .flat_map(|frame| &frame.samples)
        .map(|sample| {
            let q = sample.wire_orientation_wxyz;
            let mut data = json!({
                "index":sample.index, "end_tick":sample.end_tick,
                "duration_ticks":sample.effective_gyro_interval_ticks,
                "encoded_duration_ticks":sample.encoded_gyro_interval_ticks,
                "duration_seconds":sample.codec_interval_seconds,
                "gyro_valid":sample.gyro_valid, "recovered_gap":sample.recovered_gap,
                "acceleration_m_s2":sample.acceleration_m_s2,
                "accel_start_orientation_wxyz":sample.accel_start_orientation_wxyz,
                "angular_velocity_rad_s":sample.angular_velocity_rad_s,
                "orientation_wxyz":q, "orientation_norm":q.iter().map(|x|x*x).sum::<f64>().sqrt(),
            });
            if steam_scale {
                data["steam_rot_vel_device_xyz"] = json!(sample.steam_rot_vel_device_xyz());
                data["interval_aliased_possible"] = json!(sample.interval_aliased_possible);
            }
            data
        })
        .collect();
    let status = if decoded.motion_error.is_some() {
        "rejected"
    } else if payload.is_empty() {
        "empty_motion_payload"
    } else {
        "ok"
    };
    Ok(json!({
        "sequence":sequence, "host_us":time, "payload_bytes":payload.len(),
        "sensor_hz_assumed":frequency, "decode_status":status,
        "header":header, "samples":samples,
        "decoder_revision":decoded.decoder_revision,
        "p0_analysis":decoded.motion.as_ref().and_then(|m| m.p0_analysis.as_ref()),
    }))
}
