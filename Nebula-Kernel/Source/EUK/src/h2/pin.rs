//! Explicit pin token. It is not `Copy` or `Clone`, so a pin can be released once.
#[derive(Debug, PartialEq, Eq)]
pub struct PinGuard {
    pub(crate) slot: usize,
    pub(crate) generation: u32,
    pub(crate) instance_id: u64,
    pub(crate) active: bool,
}
impl PinGuard { pub const fn is_active(&self) -> bool { self.active } }
