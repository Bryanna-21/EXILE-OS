#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    slot: u16,
    generation: u32,
}
impl Key {
    pub const fn new(slot: u16, generation: u32) -> Self {
        Self { slot, generation }
    }
    pub const fn slot(self) -> u16 {
        self.slot
    }
    pub const fn generation(self) -> u32 {
        self.generation
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControllerId(pub u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceId(pub u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteId(pub u64);
