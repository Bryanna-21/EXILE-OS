//! Validated syscall argument decoding; no pointer is dereferenced here.
use crate::g5::abi::{RegisterArgs, MAX_ARGUMENTS, MAX_SYSCALL_NUMBER};
use crate::g5::errors::Errno;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyscallArgs { pub number: u16, pub values: [u64; MAX_ARGUMENTS] }
impl TryFrom<RegisterArgs> for SyscallArgs {
    type Error = Errno;
    fn try_from(raw: RegisterArgs) -> Result<Self, Self::Error> {
        let number = u16::try_from(raw.number).map_err(|_| Errno::NotSupported)?;
        if number >= MAX_SYSCALL_NUMBER { return Err(Errno::NotSupported); }
        Ok(Self { number, values: raw.args })
    }
}
impl SyscallArgs {
    pub fn usize_arg(&self, index: usize) -> Result<usize, Errno> {
        let v = *self.values.get(index).ok_or(Errno::Invalid)?;
        usize::try_from(v).map_err(|_| Errno::Overflow)
    }
    pub fn require_zero(&self, index: usize) -> Result<(), Errno> {
        if self.values.get(index).copied().ok_or(Errno::Invalid)? == 0 { Ok(()) } else { Err(Errno::Invalid) }
    }
}
