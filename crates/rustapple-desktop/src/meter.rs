//! Measures how fast the machine is running.

use std::time::{Duration, Instant};

/// How long to collect before showing a new result.
///
/// Shorter times make the numbers too restless to read.
const INTERVAL: Duration = Duration::from_secs(1);

/// The measured speed of the machine (REQ-UI-005).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speed {
    /// Processor speed in millions of cycles per second.
    pub megahertz: f64,
    /// Frames shown per second.
    pub frames: f64,
}

/// Works out the speed from regular readings (REQ-UI-005).
#[derive(Debug, Default)]
pub struct SpeedMeter {
    /// Time and cycle count when the current interval began.
    start: Option<(Instant, u64)>,
    frames: u32,
}

impl SpeedMeter {
    /// Takes a reading and returns the speed once per interval (REQ-UI-005).
    ///
    /// `cycles` is the machine's total, and `frames` counts those shown since
    /// the last reading.
    pub fn update(&mut self, now: Instant, cycles: u64, frames: u32) -> Option<Speed> {
        let (start, start_cycles) = *self.start.get_or_insert((now, cycles));
        self.frames += frames;
        let elapsed = now.saturating_duration_since(start);
        if elapsed < INTERVAL {
            return None;
        }
        let seconds = elapsed.as_secs_f64();
        let speed = Speed {
            megahertz: cycles.saturating_sub(start_cycles) as f64 / seconds / 1e6,
            frames: f64::from(self.frames) / seconds,
        };
        self.start = Some((now, cycles));
        self.frames = 0;
        Some(speed)
    }

    /// Starts over, after a pause or when the cycle count has been set back
    /// (REQ-UI-005).
    pub fn restart(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks the result of one interval of steady running (REQ-UI-005).
    #[test]
    fn speed_is_measured_over_an_interval() {
        let start = Instant::now();
        let mut meter = SpeedMeter::default();
        let mut result = None;
        for tick in 0..=50 {
            let now = start + Duration::from_millis(20) * tick;
            result = meter.update(now, 1_000 + u64::from(tick) * 20_000, 1);
            assert_eq!(result.is_some(), tick == 50);
        }
        let speed = result.unwrap();
        assert!((speed.megahertz - 1.0).abs() < 1e-6);
        assert!((speed.frames - 51.0).abs() < 1e-6);
    }
}
