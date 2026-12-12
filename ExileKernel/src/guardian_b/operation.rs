use super::ids::OperationId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    Write,
    Execute,
    Map,
    Admin,
    Delegate,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Operation {
    pub id: OperationId,
    pub kind: Kind,
}
impl Operation {
    pub const fn new(id: OperationId, kind: Kind) -> Self {
        Self { id, kind }
    }
}
