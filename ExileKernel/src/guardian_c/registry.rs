use super::{domain::Domain, error::{Error, Result}};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardRegistry { enabled: [bool; Domain::COUNT], locked: bool }
impl GuardRegistry {
    pub const fn new() -> Self { Self { enabled: [false; Domain::COUNT], locked: false } }
    pub const fn is_enabled(&self, domain: Domain) -> bool { self.enabled[domain.index()] && !self.locked }
    pub fn register(&mut self, domain: Domain) -> Result<()> {
        if self.locked { return Err(Error::Locked); }
        if self.enabled[domain.index()] { return Err(Error::Duplicate); }
        self.enabled[domain.index()] = true;
        Ok(())
    }
    pub fn lock(&mut self) { self.locked = true; }
    pub const fn locked(&self) -> bool { self.locked }
}
impl Default for GuardRegistry { fn default() -> Self { Self::new() } }
