#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum TrustLevel {
    Untrusted = 0,
    Constrained = 1,
    Verified = 2,
    System = 3,
}
impl TrustLevel {
    pub const fn may_request(self, ceiling: Self) -> bool {
        self as u8 <= ceiling as u8
    }
}
