#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineMode {
    pub level: bool,
    pub active_low: bool,
}
impl LineMode {
    pub const EDGE_HIGH: Self = Self {
        level: false,
        active_low: false,
    };
    pub const EDGE_LOW: Self = Self {
        level: false,
        active_low: true,
    };
    pub const LEVEL_HIGH: Self = Self {
        level: true,
        active_low: false,
    };
    pub const LEVEL_LOW: Self = Self {
        level: true,
        active_low: true,
    };
    pub const fn valid_for_message(self) -> bool {
        !self.level && !self.active_low
    }
}
