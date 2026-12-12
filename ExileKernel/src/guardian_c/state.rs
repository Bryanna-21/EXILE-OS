use super::{lifecycle::Phase, registry::GuardRegistry};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardState { pub phase: Phase, pub registered_domains: u8, pub locked: bool }
impl GuardState {
    pub fn from_parts(phase: Phase, registry: &GuardRegistry) -> Self {
        let mut count = 0;
        for domain in [super::domain::Domain::Kernel, super::domain::Domain::Device, super::domain::Domain::Process, super::domain::Domain::Service] {
            if registry.is_enabled(domain) { count += 1; }
        }
        Self { phase, registered_domains: count, locked: registry.locked() }
    }
}
