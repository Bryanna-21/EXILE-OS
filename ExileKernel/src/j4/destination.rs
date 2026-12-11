#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Cpu(u16),
    AnyCpu,
}
impl Destination {
    pub const fn cpu(self) -> Option<u16> {
        match self {
            Self::Cpu(id) => Some(id),
            Self::AnyCpu => None,
        }
    }
}
