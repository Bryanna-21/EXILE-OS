#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Dormant,
    Ready,
    Locked,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lifecycle {
    phase: Phase,
}
impl Lifecycle {
    pub const fn new() -> Self {
        Self {
            phase: Phase::Dormant,
        }
    }
    pub const fn phase(&self) -> Phase {
        self.phase
    }
    pub fn activate(&mut self, registry_ready: bool) -> bool {
        if self.phase != Phase::Dormant || !registry_ready {
            return false;
        }
        self.phase = Phase::Ready;
        true
    }
    pub fn lock(&mut self) {
        self.phase = Phase::Locked;
    }
}
impl Default for Lifecycle {
    fn default() -> Self {
        Self::new()
    }
}
