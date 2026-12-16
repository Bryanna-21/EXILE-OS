use crate::i1::types::HolderId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotGeneration(u32);
impl SlotGeneration {
    pub const fn new(v: u32) -> Option<Self> {
        if v == 0 { None } else { Some(Self(v)) }
    }
    pub const fn get(self) -> u32 {
        self.0
    }
    pub fn advance(&mut self) -> Option<Self> {
        self.0 = self.0.checked_add(1)?;
        Some(*self)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteOwner(pub HolderId);
