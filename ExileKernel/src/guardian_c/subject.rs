use crate::guardian_b::subject::Subject;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DomainSubject {
    pub domain: u16,
    pub identity: Subject,
}
impl DomainSubject {
    pub const fn new(domain: u16, identity: Subject) -> Self {
        Self { domain, identity }
    }
    pub const fn matches(self, other: Subject) -> bool {
        self.identity.id.get() == other.id.get()
            && self.identity.domain == other.domain
            && self.identity.incarnation == other.incarnation
    }
}
