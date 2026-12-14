//! Analytical, bounded spring state for visual controls only.

#[derive(Debug, Clone, Copy)]
pub(super) struct Spring {
    pub value: f32,
    pub velocity: f32,
}

impl Spring {
    pub fn at(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    pub fn step(
        &mut self,
        target: f32,
        dt: f32,
        omega: f32,
        zeta: f32,
        reduced_motion: bool,
    ) -> bool {
        if reduced_motion
            || !dt.is_finite()
            || !self.value.is_finite()
            || !self.velocity.is_finite()
        {
            *self = Self::at(target);
            return false;
        }
        let dt = dt.clamp(0.0, 1.0);
        let displacement = self.value - target;
        let damped = omega * (1.0 - zeta * zeta).max(0.0001).sqrt();
        let decay = (-zeta * omega * dt).exp();
        let (sine, cosine) = (damped * dt).sin_cos();
        self.value = target
            + decay
                * (displacement * cosine
                    + (self.velocity + zeta * omega * displacement) / damped * sine);
        self.velocity = decay
            * (self.velocity * cosine
                - (zeta * omega * self.velocity + omega * omega * displacement) / damped * sine);
        if (self.value - target).abs() < 0.001 && self.velocity.abs() < 0.01 {
            *self = Self::at(target);
            false
        } else {
            true
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct ButtonMotion {
    pub scale: Spring,
    pub x: Spring,
    pub y: Spring,
}

impl Default for ButtonMotion {
    fn default() -> Self {
        Self {
            scale: Spring::at(1.0),
            x: Spring::at(0.0),
            y: Spring::at(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specified_press_spring_settles_and_does_not_keep_repainting() {
        let mut spring = Spring::at(1.0);
        let mut active = true;
        for _ in 0..180 {
            active = spring.step(0.97, 1.0 / 60.0, 16.0, 0.6, false);
        }
        assert_eq!(spring.value, 0.97);
        assert_eq!(spring.velocity, 0.0);
        assert!(!active);
    }

    #[test]
    fn reversal_and_long_frames_remain_finite_and_bounded() {
        let mut spring = Spring::at(0.0);
        for i in 0..120 {
            let target = if i < 30 { 1.5 } else { -1.5 };
            spring.step(
                target,
                if i == 45 { 0.5 } else { 1.0 / 60.0 },
                12.0,
                0.34,
                false,
            );
            assert!(spring.value.is_finite() && spring.value.abs() < 3.5);
        }
        assert!((spring.value + 1.5).abs() < 0.01);
    }

    #[test]
    fn reduced_motion_snaps_without_velocity() {
        let mut spring = Spring {
            value: 0.4,
            velocity: 10.0,
        };
        assert!(!spring.step(1.0, 1.0 / 60.0, 17.0, 0.42, true));
        assert_eq!(spring.value, 1.0);
        assert_eq!(spring.velocity, 0.0);
    }

    #[test]
    fn analytic_solution_is_independent_of_frame_partition() {
        let mut coarse = Spring::at(0.0);
        let mut fine = Spring::at(0.0);
        coarse.step(1.0, 0.25, 16.0, 0.6, false);
        for _ in 0..15 {
            fine.step(1.0, 1.0 / 60.0, 16.0, 0.6, false);
        }
        assert!((coarse.value - fine.value).abs() < 0.00001);
        assert!((coarse.velocity - fine.velocity).abs() < 0.0001);
    }
}
