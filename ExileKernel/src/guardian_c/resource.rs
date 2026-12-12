use super::domain::Domain;
use crate::guardian_b::resource::Resource;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DomainResource {
    pub domain: Domain,
    pub resource: Resource,
}
impl DomainResource {
    pub const fn new(domain: Domain, resource: Resource) -> Self {
        Self { domain, resource }
    }
    pub fn valid(&self) -> bool {
        self.resource.class == self.domain.resource_class()
    }
}
