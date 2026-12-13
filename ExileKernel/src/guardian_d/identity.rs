use super::{
    error::{Error, Result},
    trust::TrustLevel,
};
use crate::guardian_b::{ids::SubjectId, subject::Subject};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessIdentity {
    subject: Subject,
    trust: TrustLevel,
}
impl ProcessIdentity {
    pub const fn new(subject: Subject, trust: TrustLevel) -> Result<Self> {
        if subject.id.get() == 0 || subject.incarnation == 0 {
            Err(Error::InvalidIdentity)
        } else {
            Ok(Self { subject, trust })
        }
    }
    pub const fn subject(self) -> Subject {
        self.subject
    }
    pub const fn id(self) -> SubjectId {
        self.subject.id
    }
    pub const fn incarnation(self) -> u32 {
        self.subject.incarnation
    }
    pub const fn trust(self) -> TrustLevel {
        self.trust
    }
    pub const fn same_slot(self, o: Self) -> bool {
        self.subject.id.get() == o.subject.id.get() && self.subject.domain == o.subject.domain
    }
    pub const fn same_instance(self, o: Self) -> bool {
        self.subject.id.get() == o.subject.id.get()
            && self.subject.domain == o.subject.domain
            && self.subject.incarnation == o.subject.incarnation
    }
}
