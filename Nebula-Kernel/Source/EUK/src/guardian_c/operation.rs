use crate::guardian_b::operation::Operation;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardOperation(pub Operation);
impl GuardOperation {
    pub const fn new(operation: Operation) -> Self {
        Self(operation)
    }
}
