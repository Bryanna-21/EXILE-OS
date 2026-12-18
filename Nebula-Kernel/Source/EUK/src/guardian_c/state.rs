use super::{domain::Domain, lifecycle::Phase, registry::GuardRegistry};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardState {
    pub phase: Phase,
    pub registered_domains: u8,
    pub locked: bool,
}
impl GuardState {
    pub fn from_registry(registry: &GuardRegistry) -> Self {
        let mut count = 0u8;
        for domain in [
            Domain::Kernel,
            Domain::Device,
            Domain::Process,
            Domain::Service,
        ] {
            if registry.is_registered(domain) {
                count += 1;
            }
        }
        Self {
            phase: registry.phase(),
            registered_domains: count,
            locked: registry.locked(),
        }
    }
}
