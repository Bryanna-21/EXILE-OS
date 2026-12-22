//! Inspection of the bootstrap page tables built by `entry.S` (U2).
//!
//! Before anything is built, the live tables are walked to prove what the transition may rely
//! on: the high alias (PML4 slot 511) maps every kernel segment to its linker physical address,
//! and the identity map covers the physical frames the boot code still uses. The bootstrap map
//! is made of 2 MiB RWX pages by design; this is reported, not hidden (it is replaced by the
//! transition).
use super::layout::PML4_SLOT_KERNEL_IMAGE;
use super::segments::KernelSegments;
use super::table_walk::{scan_leaves, translate, P};
use super::Error;
use crate::d5_address_space::PhysMem;
use crate::nebula_memory_contract::{PhysAddr, PhysicalMemory};
use crate::range::PhysRange;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootReport {
    /// Number of 2 MiB leaves in the bootstrap tables.
    pub huge_2m: u64,
    /// Leaves that are writable and executable (the bootstrap tables have no NX).
    pub writable_executable: u64,
}

pub fn inspect<M: PhysMem>(mem: &M, root: u64, seg: &KernelSegments) -> Result<BootReport, Error> {
    // Slot 0 (identity) and slot 511 (high alias) must both exist.
    for slot in [0u64, PML4_SLOT_KERNEL_IMAGE as u64] {
        if mem.read_u64(PhysAddr::new(root + 8 * slot)?)? & P == 0 {
            return Err(Error::BootTablesInvalid);
        }
    }
    // Every kernel segment page must translate through the alias to the linker physical address.
    for r in [seg.text, seg.rodata, seg.data, seg.stack] {
        let mut va = r.start().get();
        while va < r.end().get() {
            let leaf = translate(mem, root, va).map_err(|_| Error::BootTablesInvalid)?;
            if leaf.phys != seg.phys_of(va)? || leaf.user {
                return Err(Error::BootTablesInvalid);
            }
            va += super::ranges::PAGE;
        }
    }
    // The image's physical frames must also be reachable at their identity address.
    let image = PhysRange::new(seg.phys_start, seg.phys_end)?;
    let first = translate(mem, root, image.start()).map_err(|_| Error::BootTablesInvalid)?;
    if first.phys != image.start() {
        return Err(Error::BootTablesInvalid);
    }
    let mut huge = 0u64;
    let mut wx = 0u64;
    for (from, to) in [(0u64, 1u64), (PML4_SLOT_KERNEL_IMAGE as u64, 512)] {
        scan_leaves(mem, root, from, to, 1 << 16, |_, l| {
            if l.page_size > 4096 {
                huge += 1;
            }
            if l.writable && !l.nx {
                wx += 1;
            }
            Ok(())
        })?;
    }
    Ok(BootReport {
        huge_2m: huge,
        writable_executable: wx,
    })
}
