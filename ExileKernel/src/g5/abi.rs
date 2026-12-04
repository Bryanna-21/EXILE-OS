//! Versioned x86-64 EUK syscall ABI shared by kernel and user stubs.

pub const ABI_MAJOR: u16 = 1;
pub const ABI_MINOR: u16 = 0;
pub const ABI_VERSION: u32 = ((ABI_MAJOR as u32) << 16) | ABI_MINOR as u32;
pub const MAX_ARGUMENTS: usize = 6;
pub const MAX_SYSCALL_NUMBER: u16 = 128;

/// SYSCALL convention: number in RAX; arguments in RDI, RSI, RDX, R10, R8, R9; result in RAX.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version { pub major: u16, pub minor: u16 }
impl Version {
    pub const CURRENT: Self = Self { major: ABI_MAJOR, minor: ABI_MINOR };
    pub const fn packed(self) -> u32 { ((self.major as u32) << 16) | self.minor as u32 }
    pub const fn accepts(self, peer: Self) -> bool { self.major == peer.major && peer.minor >= self.minor }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterArgs { pub number: u64, pub args: [u64; MAX_ARGUMENTS] }
impl RegisterArgs {
    pub const fn new(number: u64, args: [u64; MAX_ARGUMENTS]) -> Self { Self { number, args } }
}
