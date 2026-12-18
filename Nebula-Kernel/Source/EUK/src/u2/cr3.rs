//! CR3 validation and activation primitive (U2).
//!
//! Validation reuses `e3::vm::x86_64::Cr3` (alignment and reserved-bit rules) and adds the
//! checks a root needs before it may ever be loaded: non-zero and entirely below the physical
//! window the kernel can reach. The hardware access sits behind `Cr3Port` so the transition
//! logic is host-testable; `HwCr3` is the only implementation that touches CR3.
//! (`e3::vm::x86_64::LocalTlb::write_cr3` is gated on `target_os = "none"`, which excludes the
//! documented host-target fallback build, so U2 keeps its own gated asm for the same two
//! instructions.)
use super::ranges::PAGE;
use super::table_walk::ADDR_MASK;
use super::Error;
use crate::e3::vm::x86_64::Cr3;

/// A CR3 value that passed `validate_root`.
pub fn validate_root(raw: u64, phys_limit: u64) -> Result<Cr3, Error> {
    let cr3 = Cr3::new(raw).map_err(|_| Error::BadCr3)?;
    let root = cr3.raw();
    if root == 0 || root.checked_add(PAGE).is_none_or(|end| end > phys_limit) {
        return Err(Error::BadCr3);
    }
    Ok(cr3)
}

/// The page-table root encoded in a live CR3 value (PCID/flag bits removed).
pub fn root_of(raw: u64) -> u64 {
    raw & ADDR_MASK
}

pub trait Cr3Port {
    fn read(&self) -> u64;
    /// # Safety
    /// Ring 0 only; `raw` must be a complete, verified root whose mappings include the
    /// currently executing code, stack and data.
    unsafe fn write(&mut self, raw: u64);
}

#[cfg(all(target_arch = "x86_64", not(test)))]
pub struct HwCr3;

#[cfg(all(target_arch = "x86_64", not(test)))]
impl Cr3Port for HwCr3 {
    fn read(&self) -> u64 {
        let v: u64;
        // SAFETY: reading CR3 has no side effects; the kernel runs at CPL0.
        unsafe {
            core::arch::asm!("mov {}, cr3", out(reg) v, options(nomem, nostack, preserves_flags));
        }
        v
    }
    unsafe fn write(&mut self, raw: u64) {
        // SAFETY: forwarded to the caller (see the trait contract).
        unsafe {
            core::arch::asm!("mov cr3, {}", in(reg) raw, options(nostack, preserves_flags));
        }
    }
}
