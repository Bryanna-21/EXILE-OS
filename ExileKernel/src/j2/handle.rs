use super::types::BindingId;
/// Non-clonable registry capability. Possession plus generation is required for mutation.
#[derive(Debug, PartialEq, Eq)]
pub struct BindingHandle {
    pub(super) tag: u32,
    pub(super) id: BindingId,
}
impl BindingHandle {
    pub const fn id(&self) -> BindingId {
        self.id
    }
}
