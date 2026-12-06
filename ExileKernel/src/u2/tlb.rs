//! Local TLB invalidation and the SMP guard (U2).
//!
//! `HwTlb` implements the existing `e3::vm::tlb::TlbInvalidator` contract on the local CPU only.
//! The existing cross-CPU mechanism (`smp::shootdown`, Mission C5) is NOT used by U2: this
//! mission switches CR3 on one CPU and refuses to run when more than one CPU is online
//! (`require_uniprocessor`), instead of claiming SMP-safe switching it has not tested.
use super::Error;
use crate::e3::vm::tlb::{TlbError, TlbInvalidator};

pub fn require_uniprocessor(online_cpus: u32) -> Result<(), Error> {
    if online_cpus == 1 { Ok(()) } else { Err(Error::Multiprocessor) }
}

/// Flushes every non-global translation after a root switch.
pub fn flush_after_switch<T: TlbInvalidator>(tlb: &mut T) -> Result<(), Error> {
    tlb.invalidate_all().map_err(|_: TlbError| Error::TlbFailure)
}

#[cfg(all(target_arch = "x86_64", not(test)))]
pub struct HwTlb;

#[cfg(all(target_arch = "x86_64", not(test)))]
impl TlbInvalidator for HwTlb {
    fn invalidate_page(&mut self, va: u64) -> Result<(), TlbError> {
        crate::virt_addr::VirtAddr::new(va).map_err(|_| TlbError::HardwareFault)?;
        // SAFETY: invlpg is a privileged, side-effect-free-on-memory instruction; CPL0 kernel.
        unsafe {
            core::arch::asm!("invlpg [{}]", in(reg) va, options(nostack, preserves_flags));
        }
        Ok(())
    }
    fn invalidate_all(&mut self) -> Result<(), TlbError> {
        // SAFETY: rewriting CR3 with its own value flushes this CPU's non-global translations.
        unsafe {
            let v: u64;
            core::arch::asm!("mov {}, cr3", out(reg) v, options(nomem, nostack, preserves_flags));
            core::arch::asm!("mov cr3, {}", in(reg) v, options(nostack, preserves_flags));
        }
        Ok(())
    }
}
