//! Keeps the emulated machine at its original speed.

use std::time::{Duration, Instant};

use rustapple_core::timing::{CPU_CLOCK_HZ, CYCLES_PER_FRAME};

/// Real time taken by one frame of the Apple II, about 16.7 milliseconds.
const FRAME_TIME: Duration =
    Duration::from_nanos(CYCLES_PER_FRAME as u64 * 1_000_000_000 / CPU_CLOCK_HZ as u64);

/// The most frames to run at once after a delay.
const MAX_CATCH_UP: u32 = 4;

/// Works out how many frames are due as real time passes (REQ-UI-007).
///
/// The caller passes in the current time, so tests do not have to wait.
#[derive(Debug)]
pub struct FramePacer {
    /// Real time taken by one frame.
    frame_time: Duration,
    last_tick: Option<Instant>,
    /// Real time that has passed but has not been emulated yet.
    owed: Duration,
}

impl Default for FramePacer {
    /// Keeps the speed of an Apple II (REQ-UI-007).
    fn default() -> Self {
        Self::new(FRAME_TIME)
    }
}

impl FramePacer {
    /// Keeps the speed of a machine whose frames take the given time
    /// (REQ-UI-007).
    pub fn new(frame_time: Duration) -> Self {
        Self {
            frame_time,
            last_tick: None,
            owed: Duration::ZERO,
        }
    }

    /// Returns how many frames to run now (REQ-UI-007).
    ///
    /// The first call only starts the clock. After a stall longer than
    /// `MAX_CATCH_UP` frames, one frame is due and the rest of the time is
    /// dropped, so the machine does not race to catch up.
    pub fn frames_due(&mut self, now: Instant) -> u32 {
        let last = self.last_tick.replace(now).unwrap_or(now);
        self.owed += now.saturating_duration_since(last);
        if self.owed > self.frame_time * MAX_CATCH_UP {
            self.owed = Duration::ZERO;
            return 1;
        }

        let mut due = 0;
        while self.owed >= self.frame_time {
            self.owed -= self.frame_time;
            due += 1;
        }
        due
    }

    /// Forgets the past, so that time spent paused is not made up for
    /// (REQ-UI-003, REQ-UI-007).
    pub fn restart(&mut self) {
        *self = Self::new(self.frame_time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that ten seconds of 5 ms ticks give the right number of frames
    /// (REQ-UI-007).
    #[test]
    fn average_speed_is_exact() {
        let start = Instant::now();
        let mut pacer = FramePacer::default();
        let frames: u32 = (0..=2_000)
            .map(|tick| pacer.frames_due(start + Duration::from_millis(5) * tick))
            .sum();
        // 10 s divided by 16.688 ms is 599.2.
        assert_eq!(frames, 599);
    }

    /// Checks that a long stall is dropped (REQ-UI-007).
    #[test]
    fn stall_is_not_caught_up() {
        let start = Instant::now();
        let mut pacer = FramePacer::default();
        pacer.frames_due(start);
        let resumed = start + Duration::from_secs(60);
        assert_eq!(pacer.frames_due(resumed), 1);
        assert_eq!(pacer.frames_due(resumed), 0);
    }

    /// Checks that a restart ignores the time before it (REQ-UI-003).
    #[test]
    fn restart_forgets_elapsed_time() {
        let start = Instant::now();
        let mut pacer = FramePacer::default();
        pacer.frames_due(start);
        pacer.restart();
        assert_eq!(pacer.frames_due(start + FRAME_TIME * 2), 0);
    }
}
