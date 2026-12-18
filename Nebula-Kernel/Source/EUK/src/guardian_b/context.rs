use super::{operation::Operation, resource::Resource, subject::Subject};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessContext {
    pub subject: Subject,
    pub resource: Resource,
    pub operation: Operation,
    pub epoch: u64,
}
impl AccessContext {
    pub const fn new(
        subject: Subject,
        resource: Resource,
        operation: Operation,
        epoch: u64,
    ) -> Self {
        Self {
            subject,
            resource,
            operation,
            epoch,
        }
    }
}
