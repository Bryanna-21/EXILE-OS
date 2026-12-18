#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Edge,
    Level,
}
impl Trigger {
    pub const fn bit(self) -> u8 {
        match self {
            Self::Edge => 1,
            Self::Level => 2,
        }
    }
}
