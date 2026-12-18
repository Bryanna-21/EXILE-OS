//! Per-process default-deny syscall availability bitmap.
use crate::g5::errors::Errno;
pub const POLICY_WORDS: usize = 2;
pub const POLICY_CALLS: usize = POLICY_WORDS * 64;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyscallPolicy { words: [u64; POLICY_WORDS], sealed: bool }
impl SyscallPolicy {
    pub const fn deny_all() -> Self { Self { words: [0; POLICY_WORDS], sealed: false } }
    pub fn allow(&mut self, number: u16) -> Result<(), Errno> {
        if self.sealed { return Err(Errno::Permission); }
        let n = number as usize; if n >= POLICY_CALLS { return Err(Errno::NotSupported); }
        self.words[n / 64] |= 1u64 << (n % 64); Ok(())
    }
    pub fn deny(&mut self, number: u16) -> Result<(), Errno> {
        if self.sealed { return Err(Errno::Permission); }
        let n = number as usize; if n >= POLICY_CALLS { return Err(Errno::NotSupported); }
        self.words[n / 64] &= !(1u64 << (n % 64)); Ok(())
    }
    pub fn permits(&self, number: u16) -> bool { let n=number as usize; n<POLICY_CALLS && self.words[n/64] & (1u64 << (n%64)) != 0 }
    pub fn seal(&mut self) { self.sealed = true; }
    pub const fn is_sealed(&self) -> bool { self.sealed }
}
impl Default for SyscallPolicy { fn default() -> Self { Self::deny_all() } }
#[cfg(test)] mod tests { use super::*; #[test] fn deny_by_default_and_seal() { let mut p=SyscallPolicy::deny_all(); assert!(!p.permits(1)); p.allow(1).unwrap(); assert!(p.permits(1)); p.seal(); assert_eq!(p.deny(1),Err(Errno::Permission)); } }
