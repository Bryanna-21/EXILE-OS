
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
    /// Stable identity of the J2 registry that issued this capability.
    /// This is an identity check, not authentication.
    pub const fn registry_tag(&self) -> u32 {
        self.tag
    }
}
