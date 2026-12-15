use super::*;
use jc2_codec::RestWindow;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct CalibrationJob {
    pub started: u64,
    pub automatic: bool,
    pub window: RestWindow,
}

#[derive(Default)]
pub(super) struct Session {
    pub signal: Arc<AtomicBool>,
    /// Only manual collection can suspend packed input and signal the radio.
    pub sweep: Option<magnetic::Sweep>,
    pub background: Option<magnetic::Sweep>,
    pub rate_epoch: Option<(u64, u64)>,
    pub magnetic_attempted: bool,
    pub gyro_attempted: bool,
    pub last_common: Option<u64>,
}

impl Processor {
    pub(super) fn reset_window(&mut self, id: &ControllerId) {
        if let Some(job) = self.calibration.get_mut(id) {
            job.window = RestWindow::default();
        }
    }

    fn set_correction(
        &mut self,
        id: &ControllerId,
        rate: Option<[f64; 3]>,
        automatic: bool,
    ) -> Result<(), String> {
        let origin = if rate.is_none() {
            BiasOrigin::None
        } else if automatic {
            BiasOrigin::AutomaticRestCalibration
        } else {
            BiasOrigin::ExplicitRestCalibration
        };
        self.decoders
            .get_mut(id)
            .ok_or("missing decoder")?
            .set_bias(BiasCalibration {
                radians_per_second: rate.unwrap_or_default(),
                origin,
            })
            .map_err(|e| e.to_string())?;
        if let Some(writer) = &mut self.recording {
            write_event(
                writer,
                &CaptureEvent::Bias {
                    id: id.clone(),
                    radians_per_second: rate,
                    automatic,
                },
            )?;
        }
        Ok(())
    }

    pub(super) fn revert_auto(&mut self, id: &ControllerId) -> Result<(), String> {
        if !self.snapshot.mock
            && self.decoders[id].bias().origin == BiasOrigin::AutomaticRestCalibration
        {
            let c = self
                .config
                .controllers
                .iter()
                .find(|c| &c.id == id)
                .ok_or("unknown controller")?;
            self.set_correction(
                id,
                c.gyro_bias_calibrated
                    .then_some(c.gyro_bias_radians_per_second),
                false,
            )?;
            self.snapshot.controllers.get_mut(id).unwrap().calibration =
                "stored rest calibration".into();
        }
        Ok(())
    }

    pub(super) fn start_sweep(&mut self, id: &ControllerId, now: u64) -> Result<(), String> {
        if !self.config.mapping.magnetic_input {
            return Err("Enable magnetic input before starting the engine".into());
        }
        let s = self.sessions.get_mut(id).ok_or("unknown controller")?;
        if s.sweep.is_some() {
            return Err("Already collecting magnetic samples".into());
        }
        self.calibration.remove(id);
        s.magnetic_attempted = true;
        self.boundary(id, now, false)?;
        let s = self.sessions.get_mut(id).unwrap();
        s.background = None;
        s.sweep = Some(magnetic::Sweep::start(now));
        s.signal.store(true, Ordering::Release);
        let v = self.snapshot.controllers.get_mut(id).unwrap();
        v.magnetic_status = "Rotate through all axes · waiting for 0x05".into();
        v.state = "calibrating".into();
        Ok(())
    }

    pub(super) fn end_sweep(&mut self, id: &ControllerId, status: String) {
        let s = self.sessions.get_mut(id).unwrap();
        s.signal.store(false, Ordering::Release);
        if s.sweep.take().or(s.background.take()).is_some() {
            let v = self.snapshot.controllers.get_mut(id).unwrap();
            v.magnetic_status = status;
            if v.state == "calibrating" {
                v.state = "waiting".into();
            }
        }
    }

    pub(super) fn common(
        &mut self,
        id: &ControllerId,
        now: u64,
        bytes: &[u8],
    ) -> Result<(), String> {
        let s = self
            .sessions
            .get_mut(id)
            .ok_or("unknown common report source")?;
        if s.last_common.is_some_and(|t| now <= t)
            || s.sweep
                .as_ref()
                .or(s.background.as_ref())
                .is_some_and(|j| now <= j.started)
        {
            return Ok(());
        }
        s.last_common = Some(now);
        if let Some(writer) = &mut self.recording {
            write_event(
                writer,
                &CaptureEvent::Common {
                    id: id.clone(),
                    micros: now,
                    bytes: bytes.to_vec(),
                },
            )?;
        }
        let view = self.snapshot.controllers.get_mut(id).unwrap();
        view.magnetic_raw = magnetic::xyz(bytes);
        view.magnetic_corrected = None;
        let Some(raw) = view.magnetic_raw else {
            view.magnetic_status = "No valid magnetic XYZ".into();
            return Ok(());
        };
        let c = self
            .config
            .controllers
            .iter_mut()
            .find(|c| &c.id == id)
            .unwrap();
        if let Some(m) = &c.magnetic_calibration {
            let corrected = m.correct(raw);
            let norm = corrected.iter().map(|n| n * n).sum::<f64>().sqrt();
            if (0.8..=1.2).contains(&norm) {
                view.magnetic_corrected = Some(corrected);
            }
        }
        if let Some(sweep) = s.sweep.as_mut().or(s.background.as_mut()) {
            let Some(m) = sweep.push(now, raw) else {
                view.magnetic_status = format!("Rotate on all axes · {} samples", sweep.count());
                return Ok(());
            };
            view.magnetic_corrected = Some(m.correct(raw));
            let label = format!("Magnetic fit · {:.1}% RMS", m.rms * 100.0);
            c.magnetic_calibration = Some(m);
            self.config_dirty = true;
            self.end_sweep(id, label);
        }
        Ok(())
    }

    pub(super) fn start_auto(&mut self, id: &ControllerId, now: u64) {
        if self.trial.is_some() {
            return;
        }
        if self.snapshot.mock {
            return;
        }
        let c = self
            .config
            .controllers
            .iter()
            .find(|c| &c.id == id)
            .unwrap();
        let s = self.sessions.get_mut(id).unwrap();
        if s.sweep.is_some() || self.calibration.contains_key(id) {
            return;
        }
        if self.config.mapping.magnetic_input
            && self.config.mapping.auto_magnetic
            && !s.magnetic_attempted
            && c.magnetic_calibration.is_none()
        {
            // Opt-in background calibration can only consume 0x05 data
            // delivered alongside normal input. Never issue a selector here.
            s.magnetic_attempted = true;
            s.background = Some(magnetic::Sweep::start(now));
            self.snapshot
                .controllers
                .get_mut(id)
                .unwrap()
                .magnetic_status = "Auto · waiting for concurrent magnetic samples".into();
        }
        if self.config.mapping.auto_gyro && !s.gyro_attempted {
            s.gyro_attempted = true;
            let view = self.snapshot.controllers.get_mut(id).unwrap();
            if !c.gyro_bias_calibrated {
                view.calibration = "Manual calibration required".into();
            } else {
                self.calibration.insert(
                    id.clone(),
                    CalibrationJob {
                        started: now,
                        automatic: true,
                        window: RestWindow::default(),
                    },
                );
                view.calibration = "Auto · rest flat for 3 s".into();
            }
        }
    }

    pub(super) fn clear_calibration(&mut self, id: &ControllerId) -> Result<(), String> {
        let c = self
            .config
            .controllers
            .iter_mut()
            .find(|c| &c.id == id)
            .ok_or("unknown controller")?;
        c.magnetic_calibration = None;
        c.gyro_bias_calibrated = false;
        c.gyro_bias_radians_per_second = [0.0; 3];
        self.config_dirty = true;
        self.calibration.remove(id);
        self.end_sweep(id, "Cancelled".into());
        let s = self.sessions.get_mut(id).unwrap();
        s.magnetic_attempted = true;
        s.gyro_attempted = true;
        self.set_correction(id, None, false)?;
        let v = self.snapshot.controllers.get_mut(id).unwrap();
        v.calibration = "not calibrated".into();
        v.magnetic_status = "not calibrated".into();
        v.magnetic_corrected = None;
        Ok(())
    }

    pub(super) fn check_calibration(&mut self, now: u64) -> Result<(), String> {
        let expired: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, s)| {
                s.sweep
                    .as_ref()
                    .or(s.background.as_ref())
                    .is_some_and(|s| now.saturating_sub(s.started) >= 60_000_000)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.end_sweep(&id, "Not enough valid magnetic coverage".into());
        }
        let ready: Vec<_> = self
            .calibration
            .iter()
            .filter(|(_, job)| now.saturating_sub(job.started) >= 3_000_000)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ready {
            let job = self.calibration.remove(&id).unwrap();
            let c = self
                .config
                .controllers
                .iter_mut()
                .find(|c| c.id == id)
                .unwrap();
            let rate = if job.automatic {
                job.window.automatic(c.gyro_bias_radians_per_second)
            } else {
                job.window.estimate()
            };
            if let Some(rate) = rate {
                if !job.automatic {
                    c.gyro_bias_calibrated = true;
                    c.gyro_bias_radians_per_second = rate;
                    self.config_dirty = true;
                }
                self.set_correction(&id, Some(rate), job.automatic)?;
                self.snapshot.controllers.get_mut(&id).unwrap().calibration = if job.automatic {
                    "Auto calibrated · this connection"
                } else {
                    "Rest calibration accepted"
                }
                .into();
            } else {
                self.snapshot.controllers.get_mut(&id).unwrap().calibration =
                    "Rejected · previous bias retained".into();
            }
        }
        Ok(())
    }
}
