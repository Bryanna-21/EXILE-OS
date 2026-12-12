use crate::guardian_b::resource::Resource;
use super::domain::Domain;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DomainResource { pub domain: Domain, pub resource: Resource }
impl DomainResource {
    pub const fn new(domain: Domain, resource: Resource) -> Self { Self { domain, resource } }
    pub const fn valid(&self) -> bool { self.resource.class == self.domain.resource_class() }
}
