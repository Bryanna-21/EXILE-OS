#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SecurityMode {
    Learning = 1,
    AuditOnly = 2,
    Enforce = 3,
    Lockdown = 4,
}
impl SecurityMode {
    pub const fn tightens(self, old: Self) -> bool {
        self as u8 >= old as u8
    }
    pub const fn authorizes(self) -> bool {
        matches!(self, Self::Enforce)
    }
}
