#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Capability {
    Execute = 0,
    Spawn = 1,
    IpcSend = 2,
    IpcReceive = 3,
    ServiceRegister = 4,
    ServiceAdmin = 5,
    MemoryShare = 6,
    DeviceRequest = 7,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CapabilitySet(u32);
impl CapabilitySet {
    pub const NONE: Self = Self(0);
    pub const fn from_bits(v: u32) -> Self {
        Self(v)
    }
    pub const fn bits(self) -> u32 {
        self.0
    }
    pub const fn contains(self, c: Capability) -> bool {
        self.0 & (1u32 << c as u8) != 0
    }
    pub const fn with(self, c: Capability) -> Self {
        Self(self.0 | (1u32 << c as u8))
    }
    pub const fn without(self, c: Capability) -> Self {
        Self(self.0 & !(1u32 << c as u8))
    }
    pub const fn is_subset_of(self, ceiling: Self) -> bool {
        self.0 & !ceiling.0 == 0
    }
}
