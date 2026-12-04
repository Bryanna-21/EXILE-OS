//! Stable negative errno-style syscall results (returned in RAX).

#[repr(i64)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Errno {
    Permission = 1, NoEntry = 2, Interrupted = 4, Io = 5, BadHandle = 9,
    Again = 11, NoMemory = 12, Fault = 14, Busy = 16, Invalid = 22,
    TooManyFiles = 24, NotSupported = 38,
    Overflow = 75, Protocol = 71,
}
impl Errno { pub const fn result(self) -> i64 { -(self as i64) } }
pub const ENOSYS: i64 = -(Errno::NotSupported as i64);
pub const EABI: i64 = -(Errno::Protocol as i64);
