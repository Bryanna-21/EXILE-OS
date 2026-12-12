use super::{context::AccessContext, operation::Operation, resource::Resource, subject::Subject};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Allow,
    Deny,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub id: u32,
    subject: Subject,
    resource: Resource,
    operation: Operation,
    pub effect: Effect,
}
impl Rule {
    pub const fn new(
        id: u32,
        subject: Subject,
        resource: Resource,
        operation: Operation,
        effect: Effect,
    ) -> Option<Self> {
        if id == 0 {
            None
        } else {
            Some(Self {
                id,
                subject,
                resource,
                operation,
                effect,
            })
        }
    }
    pub fn matches(self, c: &AccessContext) -> bool {
        self.subject.id.get() == c.subject.id.get()
            && self.subject.domain == c.subject.domain
            && self.subject.incarnation == c.subject.incarnation
            && self.resource == c.resource
            && self.operation == c.operation
    }
    pub fn same(self, o: Self) -> bool {
        self.subject == o.subject && self.resource == o.resource && self.operation == o.operation
    }
}
