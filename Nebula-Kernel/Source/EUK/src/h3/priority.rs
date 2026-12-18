#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Priority { Background = 0, Low = 1, Normal = 2, High = 3, Critical = 4 }
impl Default for Priority { fn default() -> Self { Self::Normal } }
