//! Controlled bootstrap-to-kernel address-space transition (U2).
//!
//! Order of operations (all of 1-7 are side-effect free):
//!  1. exactly one CPU is online, interrupts are off, NXE is enabled;
//!  2. the live CR3 is the bootstrap root the caller says it is, and the new root is valid
//!     (aligned, non-zero, reachable, different from the old one);
//!  3. the executing RIP lies in kernel text and RSP in the kernel stack;
//!  4. EVERY page of text, rodata, data and the stack translates to the same physical frame in
//!     the old and the new root, with the new permissions correct (text RX, stack RW+NX);
//!  5. CR3 is loaded, the local TLB flushed, the readback checked;
//!  6. the caller's verifier runs against the now-active state;
//!  7. on ANY failure after step 5 the old CR3 is restored (the old tables are untouched).
//! Because the high text is mapped identically in both roots, execution continues at the same
//! virtual address after the switch; no trampoline or return-address fix-up is needed.
use super::cr3::{root_of, validate_root, Cr3Port};
use super::segments::KernelSegments;
use super::stack_map::StackInfo;
use super::table_walk::translate;
use super::tlb::{flush_after_switch, require_uniprocessor};
use super::Error;
use crate::d5_address_space::PhysMem;
use crate::e3::vm::tlb::TlbInvalidator;

pub const RFLAGS_IF: u64 = 1 << 9;
pub const EFER_NXE: u64 = 1 << 11;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuSnapshot {
    pub rip: u64,
    pub rsp: u64,
    pub rflags: u64,
    pub cr3: u64,
    pub efer: u64,
    pub online_cpus: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct TransitionInput<'a> {
    pub segments: &'a KernelSegments,
    pub stack: StackInfo,
    pub old_root: u64,
    pub new_root: u64,
    pub cpu: CpuSnapshot,
    /// Physical window the kernel can currently reach (the identity map limit).
    pub phys_limit: u64,
}

fn check_equivalent<M: PhysMem>(
    mem: &M,
    old: u64,
    new: u64,
    seg: &KernelSegments,
) -> Result<(), Error> {
    use super::ranges::PAGE;
    let groups = [
        (seg.text, Error::CodeNotMapped, false, false),
        (seg.rodata, Error::CodeNotMapped, false, true),
        (seg.data, Error::StackNotMapped, true, true),
        (seg.stack, Error::StackNotMapped, true, true),
    ];
    for (r, err, writable, nx) in groups {
        let mut va = r.start().get();
        while va < r.end().get() {
            let a = translate(mem, old, va).map_err(|_| err)?;
            let b = translate(mem, new, va).map_err(|_| err)?;
            if a.phys != b.phys || b.user || b.writable != writable || b.nx != nx {
                return Err(err);
            }
            va += PAGE;
        }
    }
    Ok(())
}

pub fn check_preconditions<M: PhysMem>(mem: &M, i: &TransitionInput<'_>) -> Result<(), Error> {
    require_uniprocessor(i.cpu.online_cpus)?;
    if i.cpu.rflags & RFLAGS_IF != 0 {
        return Err(Error::InterruptsEnabled);
    }
    if i.cpu.efer & EFER_NXE == 0 {
        return Err(Error::NoNx);
    }
    if root_of(i.cpu.cr3) != i.old_root {
        return Err(Error::ActiveCr3Mismatch);
    }
    validate_root(i.old_root, i.phys_limit)?;
    validate_root(i.new_root, i.phys_limit)?;
    if i.new_root == i.old_root {
        return Err(Error::BadCr3);
    }
    let seg = i.segments;
    if !(seg.text.start().get() <= i.cpu.rip && i.cpu.rip < seg.text.end().get()) {
        return Err(Error::CodeNotMapped);
    }
    if !i.stack.contains_rsp(i.cpu.rsp) {
        return Err(Error::StackNotMapped);
    }
    check_equivalent(mem, i.old_root, i.new_root, seg)
}

/// Performs the switch. On any failure the previous CR3 is restored before returning.
///
/// # Safety
/// Ring 0, single CPU, interrupts disabled, `port` must be the real CR3 (or a faithful fake),
/// and `mem` must read the same physical memory the CPU walks.
pub unsafe fn execute<M, P, T, V>(
    mem: &M,
    port: &mut P,
    tlb: &mut T,
    i: &TransitionInput<'_>,
    verify: V,
) -> Result<(), Error>
where
    M: PhysMem,
    P: Cr3Port,
    T: TlbInvalidator,
    V: FnOnce(&M) -> Result<(), Error>,
{
    check_preconditions(mem, i)?;
    let old_raw = i.cpu.cr3;
    // SAFETY: preconditions proved the new root maps the running code and stack identically.
    unsafe { port.write(i.new_root) };
    let outcome = (|| {
        flush_after_switch(tlb)?;
        if root_of(port.read()) != i.new_root {
            return Err(Error::ActiveCr3Mismatch);
        }
        verify(mem)
    })();
    if outcome.is_err() {
        // SAFETY: the old root is untouched and still maps everything we execute from.
        unsafe { port.write(old_raw) };
        let _ = flush_after_switch(tlb);
    }
    outcome
}
