// SPDX-License-Identifier: GPL-3.0-only
//! Replay Integrated 04's private endpoint pairs. Prints only aggregate counts.
//! Use an extracted inputs/ directory. No captures are included with this example.

use jc2_codec::{Decoder, P0State};
use jc2_core::{RawReport, ReportFormat, Side};
use std::{error::Error, fs, path::PathBuf};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn fields<const N: usize>(row: &str) -> Result<[i64; N]> {
    let mut result = [0; N];
    let mut words = row.split_ascii_whitespace();
    for x in &mut result {
        *x = words.next().ok_or("missing column")?.parse()?;
    }
    if words.next().is_some() {
        return Err("extra column".into());
    }
    Ok(result)
}

fn make_report(row: [i64; 8], received_micros: u64) -> Result<(RawReport, [u32; 4])> {
    let [_, _, tick, duration, selector, a, b, c] = row;
    let code = [
        selector.try_into()?,
        a.try_into()?,
        b.try_into()?,
        c.try_into()?,
    ];
    if !(0..4096).contains(&tick)
        || !(1..4096).contains(&duration)
        || selector >= 4
        || b >= (1 << 31)
        || c >= (1 << 31)
    {
        return Err("invalid field width".into());
    }
    let raw = selector as u128 | ((a as u128) << 2) | ((b as u128) << 34) | ((c as u128) << 65);
    // Rebuild just the P0 envelope, timing and quaternion. All other fields
    // (including acceleration) are synthetic and are not evaluated here.
    let mut bytes = vec![0; 63];
    bytes[15] = 30;
    bytes[16..20].copy_from_slice(&((tick | duration << 12) as u32).to_le_bytes());
    bytes[20..32].copy_from_slice(&raw.to_le_bytes()[..12]);
    Ok((
        RawReport {
            controller_id: "test".into(),
            adapter_id: "test".into(),
            side: Side::Right,
            format: ReportFormat::RawGatt,
            received_micros,
            bytes,
        },
        code,
    ))
}

fn main() -> Result<()> {
    let directory = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("expected inputs directory")?,
    );
    let frames = fs::read_to_string(directory.join("p0.txt"))?
        .lines()
        .map(fields::<8>)
        .collect::<Result<Vec<_>>>()?;
    let witnesses = fs::read_to_string(directory.join("witness.txt"))?;
    let mut rows = witnesses.lines();
    let (mut pairs, mut matched, mut incomplete, mut extended, mut peak) = (0, 0, 0, 0, 0);
    for line in fs::read_to_string(directory.join("pairs.txt"))?.lines() {
        let [_, start, end] = fields::<3>(line)?;
        let [x, y, z, w, i, j, k] = fields::<7>(rows.next().ok_or("missing witness")?)?;
        let counts = [x.try_into()?, y.try_into()?, z.try_into()?];
        let (first, a) = make_report(*frames.get(start as usize).ok_or("start index")?, 0)?;
        let (last, b) = make_report(*frames.get(end as usize).ok_or("end index")?, 1250)?;
        let mut witness =
            P0State::new([w, i, j, k].map(|v| f32::from_bits(v as u32))).ok_or("invalid start")?;
        assert_eq!(witness.code(), Some(a));
        witness.step(counts);
        assert_eq!(witness.code(), Some(b));
        let mut decoder = Decoder::default();
        decoder.set_p0_analysis(true);
        decoder.decode(&first)?;
        let result = decoder
            .decode(&last)?
            .motion
            .and_then(|f| f.p0_analysis)
            .ok_or("ineligible pair")?;
        assert_eq!(result.counts_candidate, Some(counts));
        pairs += 1;
        matched += usize::from(result.matched);
        incomplete += usize::from(!result.matched && !result.search_complete);
        extended += usize::from(result.matched && result.states_tested > 4096);
        peak = peak.max(result.states_tested);
    }
    assert!(pairs > 0 && rows.next().is_none());
    println!(
        "pairs {pairs}, matched {matched}, incomplete {incomplete}, matches after 4096 {extended}, peak {peak}"
    );
    Ok(())
}
