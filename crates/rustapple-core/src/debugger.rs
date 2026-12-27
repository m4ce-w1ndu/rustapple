//! Breakpoints and the conditions under which the machine stops.

use std::collections::BTreeSet;

use crate::cpu::Cpu;

/// Why the machine stopped before the end of a frame (REQ-DEBUG-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// It reached a breakpoint at this address.
    Breakpoint(u16),
    /// It finished what [`Debugger::finish_when`] had asked for.
    Finished,
}

/// The end of a step that takes more than one instruction (REQ-DEBUG-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    /// The program counter has arrived at `address` and the stack pointer is
    /// `sp` again.
    ///
    /// The stack pointer matters when a subroutine calls itself. The address is
    /// then passed several times before the outermost call returns.
    Return {
        /// The address behind the call.
        address: u16,
        /// The stack pointer before the call.
        sp: u8,
    },
    /// The stack pointer has risen above this value, which happens when the
    /// current subroutine returns.
    Leave {
        /// The stack pointer inside the subroutine.
        sp: u8,
    },
}

/// The debugger's part of the machine (REQ-DEBUG-004).
#[derive(Debug, Clone, Default)]
pub struct Debugger {
    breakpoints: BTreeSet<u16>,
    goal: Option<Goal>,
}

impl Debugger {
    /// Sets a breakpoint or removes it, and says whether it is set now
    /// (REQ-DEBUG-004).
    pub fn toggle_breakpoint(&mut self, address: u16) -> bool {
        if self.breakpoints.remove(&address) {
            return false;
        }
        self.breakpoints.insert(address)
    }

    /// Returns the breakpoints in the order of their addresses
    /// (REQ-DEBUG-004).
    pub fn breakpoints(&self) -> impl Iterator<Item = u16> {
        self.breakpoints.iter().copied()
    }

    /// Says whether there is a breakpoint at an address (REQ-DEBUG-004).
    pub fn has_breakpoint(&self, address: u16) -> bool {
        self.breakpoints.contains(&address)
    }

    /// Lets the machine run until a goal is reached or a breakpoint comes first
    /// (REQ-DEBUG-004).
    pub fn finish_when(&mut self, goal: Goal) {
        self.goal = Some(goal);
    }

    /// Forgets the goal, for example because the user paused the machine
    /// (REQ-DEBUG-004).
    pub fn cancel(&mut self) {
        self.goal = None;
    }

    /// Decides after each instruction whether to stop (REQ-DEBUG-004).
    ///
    /// The instruction at a breakpoint has not been executed yet when this
    /// stops. Continuing executes it first, so the same breakpoint does not
    /// stop the machine twice.
    pub(crate) fn check(&mut self, cpu: &Cpu) -> Option<StopReason> {
        let is_reached = match self.goal {
            Some(Goal::Return { address, sp }) => cpu.pc == address && cpu.sp == sp,
            Some(Goal::Leave { sp }) => cpu.sp > sp,
            None => false,
        };
        let reason = if is_reached {
            StopReason::Finished
        } else if !self.breakpoints.is_empty() && self.breakpoints.contains(&cpu.pc) {
            StopReason::Breakpoint(cpu.pc)
        } else {
            return None;
        };
        self.goal = None;
        Some(reason)
    }
}
