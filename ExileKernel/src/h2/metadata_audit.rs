//! Capacity accounting helpers for fixed-size H2 metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capacity { pub slots: usize, pub used: usize }
impl Capacity {
    pub fn available(self) -> usize { self.slots.saturating_sub(self.used) }
    pub fn is_consistent(self) -> bool { self.used <= self.slots }
}
