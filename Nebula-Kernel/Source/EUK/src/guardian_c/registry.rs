use super::{
    domain::Domain,
    error::{Error, Result},
    lifecycle::{Lifecycle, Phase},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardRegistry {
    enabled: [bool; Domain::COUNT],
    lifecycle: Lifecycle,
}
impl GuardRegistry {
    pub const fn new() -> Self {
        Self {
            enabled: [false; Domain::COUNT],
            lifecycle: Lifecycle::new(),
        }
    }
    pub const fn is_registered(&self, domain: Domain) -> bool {
        self.enabled[domain.index()]
    }
    pub const fn is_enabled(&self, domain: Domain) -> bool {
        self.is_registered(domain) && matches!(self.lifecycle.phase(), Phase::Ready)
    }
    pub const fn phase(&self) -> Phase {
        self.lifecycle.phase()
    }
    pub fn register(&mut self, domain: Domain) -> Result<()> {
        if self.lifecycle.phase() != Phase::Dormant {
            return Err(Error::Locked);
        }
        if self.enabled[domain.index()] {
            return Err(Error::Duplicate);
        }
        self.enabled[domain.index()] = true;
        Ok(())
    }
    pub fn activate(&mut self) -> bool {
        let mut any = false;
        for enabled in self.enabled {
            any |= enabled;
        }
        self.lifecycle.activate(any)
    }
    pub fn lock(&mut self) {
        self.lifecycle.lock();
    }
    pub const fn locked(&self) -> bool {
        matches!(self.lifecycle.phase(), Phase::Locked)
    }
}
impl Default for GuardRegistry {
    fn default() -> Self {
        Self::new()
    }
}
