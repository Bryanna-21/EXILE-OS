#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Polarity {
    ActiveHigh,
    ActiveLow,
}
impl Polarity {
    pub const fn bit(self) -> u8 {
        match self {
            Self::ActiveHigh => 1,
            Self::ActiveLow => 2,
        }
    }
}
