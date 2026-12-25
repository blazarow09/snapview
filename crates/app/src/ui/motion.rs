//! Values that move to a target over a short time. Reading one never starts a timer: whoever
//! draws asks `is_moving` and draws again if so.

use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::BOOL;

#[derive(Clone, Copy, Debug)]
pub struct Motion {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
}

impl Motion {
    pub fn at(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            start: Instant::now(),
            duration: Duration::ZERO,
        }
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn value(&self) -> f32 {
        self.value_at(Instant::now())
    }

    /// Heads for another target from wherever the value is now.
    pub fn go(&mut self, to: f32, duration: Duration) {
        self.go_from(
            Instant::now(),
            to,
            if is_enabled() {
                duration
            } else {
                Duration::ZERO
            },
        );
    }

    pub fn jump(&mut self, to: f32) {
        *self = Self::at(to);
    }

    pub fn is_moving(&self) -> bool {
        self.from != self.to && self.start.elapsed() < self.duration
    }

    fn go_from(&mut self, now: Instant, to: f32, duration: Duration) {
        *self = Self {
            from: self.value_at(now),
            to,
            start: now,
            duration,
        };
    }

    fn value_at(&self, now: Instant) -> f32 {
        let passed = now.saturating_duration_since(self.start);
        if passed >= self.duration {
            return self.to;
        }
        let left = 1.0 - passed.as_secs_f32() / self.duration.as_secs_f32();
        self.to + (self.from - self.to) * left.powi(4)
    }
}

/// The "Animation effects" switch in Windows' settings.
pub fn is_enabled() -> bool {
    let mut on = BOOL::from(true);
    let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            flags,
        )
    };
    read.is_err() || on.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases_out_and_can_be_turned_around() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut m = Motion::at(0.0);
        m.go_from(start, 1.0, Duration::from_millis(100));
        assert_eq!(m.value_at(start), 0.0);
        let half = m.value_at(at(50));
        assert!(half > 0.9 && half < 1.0, "most of the way in half the time");
        assert_eq!(m.value_at(at(100)), 1.0);
        m.go_from(at(50), 0.0, Duration::from_millis(100));
        assert_eq!(m.value_at(at(50)), half, "no jump");
        assert!(m.value_at(at(60)) < half);
        assert_eq!((m.value_at(at(500)), m.target()), (0.0, 0.0));
    }
}
