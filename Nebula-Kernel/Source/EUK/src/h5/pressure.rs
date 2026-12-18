use crate::h3::pressure::Pressure;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PressureTransition {
    pub previous: Pressure,
    pub current: Pressure,
    pub escalated: bool,
}
#[derive(Debug, Clone, Copy)]
pub struct PressureController {
    current: Pressure,
    pending_recovery: Option<Pressure>,
    recovery_count: u8,
}
impl PressureController {
    pub const fn new() -> Self {
        Self {
            current: Pressure::Normal,
            pending_recovery: None,
            recovery_count: 0,
        }
    }
    pub const fn current(&self) -> Pressure {
        self.current
    }

    /// Escalation is immediate. Recovery requires the same lower classification
    /// for `required` consecutive fresh samples, preventing threshold oscillation.
    pub fn observe(&mut self, next: Pressure, required: u8) -> Option<PressureTransition> {
        let old = self.current;
        let old_rank = rank(old);
        let next_rank = rank(next);
        if next_rank > old_rank {
            self.current = next;
            self.pending_recovery = None;
            self.recovery_count = 0;
            return Some(PressureTransition {
                previous: old,
                current: next,
                escalated: true,
            });
        }
        if next_rank == old_rank {
            self.pending_recovery = None;
            self.recovery_count = 0;
            return None;
        }
        if self.pending_recovery == Some(next) {
            self.recovery_count = self.recovery_count.saturating_add(1);
        } else {
            self.pending_recovery = Some(next);
            self.recovery_count = 1;
        }
        if self.recovery_count >= required {
            self.current = next;
            self.pending_recovery = None;
            self.recovery_count = 0;
            return Some(PressureTransition {
                previous: old,
                current: next,
                escalated: false,
            });
        }
        None
    }
}
impl Default for PressureController {
    fn default() -> Self {
        Self::new()
    }
}
pub const fn rank(p: Pressure) -> u8 {
    match p {
        Pressure::Normal => 0,
        Pressure::Elevated => 1,
        Pressure::High => 2,
        Pressure::Critical => 3,
    }
}
