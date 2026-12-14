// SPDX-License-Identifier: GPL-3.0-only
// Adapted from PackedSampleClock, SmokeyMcGames and contributors, revision 1e5f843.

/// Half-second minimum-arrival anchor with a 2% slew bound.
/// This intentionally does not change the codec's frequency or infer radio latency.
#[derive(Clone, Debug, Default)]
pub(crate) struct SampleClock {
    valid: bool,
    anchor_micros: f64,
    target_anchor_micros: f64,
    window_minimum_micros: f64,
    window_host_micros: u64,
    previous_host_micros: u64,
    previous_tick: u16,
    accumulated_ticks: u64,
}

impl SampleClock {
    pub(crate) fn end_time(&mut self, tick: u16, host_micros: u64, frequency: f64) -> f64 {
        let arrival = host_micros as f64;
        if !self.valid
            || host_micros < self.previous_host_micros
            || host_micros - self.previous_host_micros >= 2_000_000
        {
            self.anchor_micros = arrival;
            self.target_anchor_micros = arrival;
            self.window_minimum_micros = arrival;
            self.window_host_micros = host_micros;
            self.accumulated_ticks = 0;
            self.valid = true;
        } else {
            let delta = tick.wrapping_sub(self.previous_tick) & 4095;
            self.accumulated_ticks += u64::from(delta);
            let arrival_anchor = arrival - self.accumulated_ticks as f64 * 1_000_000.0 / frequency;
            self.window_minimum_micros = self.window_minimum_micros.min(arrival_anchor);
            if host_micros - self.window_host_micros >= 500_000 {
                self.target_anchor_micros = self.window_minimum_micros;
                self.window_minimum_micros = arrival_anchor;
                self.window_host_micros = host_micros;
            }
            let limit = f64::from(delta) * 1_000_000.0 / frequency / 50.0;
            let correction = (self.target_anchor_micros - self.anchor_micros).clamp(-limit, limit);
            self.anchor_micros = (self.anchor_micros + correction).min(arrival_anchor);
        }
        self.previous_tick = tick;
        self.previous_host_micros = host_micros;
        self.anchor_micros + self.accumulated_ticks as f64 * 1_000_000.0 / frequency
    }
}
