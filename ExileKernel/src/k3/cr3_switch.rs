//! Explicit CR3 activation boundary for a D5 address space.
//!
//! # Safety
//! The caller must prove that the supplied address space contains the complete kernel
//! The kernel upper-half mapping is complete; its page-table frames remain owned and pinned, and all
//! required kernel stacks/entry mappings are present, and that no remote CPU can still
//! use the previous address space. D5 itself documents that the current bootstrap
//! lower-half mapping is not a valid kernel template. This function is not called by
//! the default boot path.
use crate::address_space::AddressSpace;

/// Activate an address space only after the platform integration has established
/// every invariant listed in the module safety contract.
pub unsafe fn activate_after_kernel_mapping_verified(space: &AddressSpace) {
    // SAFETY: forwarded to the caller, whose obligations are documented above.
    unsafe { space.activate() };
}

/// Switch to another D5 address-space root at a controlled kernel boundary.
///
/// # Safety
/// The caller must prove that cr3 is a live, page-aligned PML4 whose upper half is the
/// complete, pinned kernel mapping used by the currently executing kernel. All code, data,
/// syscall-entry state and the active kernel stack must be mapped identically in both roots.
/// This helper is single-CPU only: it performs a local CR3 reload and does not send remote TLB
/// shootdowns, coordinate other CPUs, or provide PCID/global-page lifetime management.
pub unsafe fn activate_cr3_value(cr3: u64) -> Result<(), Cr3SwitchError> {
    if cr3 == 0 || cr3 & 0xFFF != 0 || cr3 >= (1u64 << 52) {
        return Err(Cr3SwitchError::InvalidRoot);
    }
    // Serialize the hardware CR3 write and residency publication with D5's all-CPU
    // reclamation gate. Preemption is disabled; interrupts remain enabled for TLB IPIs.
    #[cfg(all(euk_k4_smp, target_arch = "x86_64", not(test)))]
    let _transition = crate::k4::cross_cpu_teardown::lock_address_space_transitions()
        .map_err(|_| Cr3SwitchError::TransitionBusy)?;
    // SAFETY: forwarded from the caller; the root's complete kernel half and lifetime are
    // required by this function's contract. MOV CR3 flushes this CPU's non-global translations.
    unsafe {
        core::arch::asm!(
            "mov cr3, {root}",
            root = in(reg) cr3,
            options(nostack, preserves_flags)
        );
    }
    // Keep the per-CPU residency ledger in sync with the hardware root. K4 uses this
    // publication to refuse teardown while any online CPU still runs the process space.
    #[cfg(euk_k4_smp)]
    crate::smp::cpu_local::current().set_active_cr3(cr3);
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cr3SwitchError {
    InvalidRoot,
    TransitionBusy,
}
