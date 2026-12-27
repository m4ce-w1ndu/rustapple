//! The mouse of the Macintosh Plus (REQ-MAC-009).

/// Lines of the mouse on port B.
const X_PHASE: u8 = 0x10;
const Y_PHASE: u8 = 0x20;
const BUTTON_UP: u8 = 0x08;

/// The mouse (REQ-MAC-009).
///
/// A wheel inside the mouse gives two signals for each direction. The first one
/// changes with every step and raises an interrupt. Comparing it with the second
/// tells the program which way the mouse went.
#[derive(Debug, Clone, Default)]
pub struct Mouse {
    /// Steps that still have to be reported, to the right and downwards.
    waiting: [i32; 2],
    /// The first signal of each direction.
    steps: [bool; 2],
    phases: [bool; 2],
    /// Whether the button is held down.
    pub is_pressed: bool,
}

impl Mouse {
    /// Moves the mouse to the right and downwards (REQ-MAC-009).
    pub fn move_by(&mut self, x: i32, y: i32) {
        self.waiting[0] = self.waiting[0].saturating_add(x);
        self.waiting[1] = self.waiting[1].saturating_add(y);
    }

    /// Reports one step of each direction that has any left, and returns the
    /// first signals (REQ-MAC-009).
    pub fn step(&mut self) -> [bool; 2] {
        for axis in 0..2 {
            let direction = self.waiting[axis].signum();
            if direction == 0 {
                continue;
            }
            self.waiting[axis] -= direction;
            self.steps[axis] = !self.steps[axis];
            // To the right the signals differ after a step, and downwards they
            // are equal, because the wheels sit on different sides.
            let is_equal = (direction > 0) == (axis == 1);
            self.phases[axis] = self.steps[axis] == is_equal;
        }
        self.steps
    }

    /// Returns the levels on port B (REQ-MAC-009).
    pub fn lines(&self) -> u8 {
        let mut lines = if self.is_pressed { 0 } else { BUTTON_UP };
        for (phase, line) in self.phases.into_iter().zip([X_PHASE, Y_PHASE]) {
            if phase {
                lines |= line;
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that every step changes the first signal and that the second one
    /// shows the direction (REQ-MAC-009).
    #[test]
    fn signals_show_the_direction() {
        for direction in [1, -1] {
            let mut mouse = Mouse::default();
            mouse.move_by(direction * 2, direction);
            for (index, x_step) in [true, false, false].into_iter().enumerate() {
                let steps = mouse.step();
                assert_eq!(steps, [x_step, true]);
                if index < 2 {
                    let is_equal = (mouse.lines() & X_PHASE != 0) == x_step;
                    assert_eq!(is_equal, direction < 0);
                }
                assert_eq!(mouse.lines() & Y_PHASE != 0, direction > 0);
            }
        }
    }
}
