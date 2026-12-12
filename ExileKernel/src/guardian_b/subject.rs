use super::ids::SubjectId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subject {
    pub id: SubjectId,
    pub domain: u16,
    pub incarnation: u32,
}
impl Subject {
    pub const fn new(id: SubjectId, domain: u16, incarnation: u32) -> Self {
        Self {
            id,
            domain,
            incarnation,
        }
    }
}
