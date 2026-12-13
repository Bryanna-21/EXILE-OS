//! Explicit CR3 activation boundary for a D5 address space.
//!
//! # Safety
//! The caller must prove that the supplied address space contains the complete kernel
//! mapping. The kernel upper-half mapping must be complete before activation; its that its page-table frames remain owned and pinned, that all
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
