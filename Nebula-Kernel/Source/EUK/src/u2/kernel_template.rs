//! Shared kernel-half page-table template (U2).
//!
//! The template is a PML4 whose slots 256..512 hold the kernel mappings and whose slots 0..256
//! are EMPTY. D5 `AddressSpace::new` copies PML4 entries 256..512 from the PML4 handed to it, so
//! the template must contain EVERY upper-half slot the kernel will ever use: the slots for the
//! image, the direct map and the kernel-stack area are therefore created up front even when
//! empty, and later changes happen below them, visible to every space.
//!
//! The kernel's own live root is the template plus the transitional identity window in slot 0.
//! The window is not part of the template; user address spaces never inherit it.
use super::Error;
use super::layout::{
    KERNEL_HALF_FIRST_SLOT, KSTACK_AREA_BASE, PML4_SLOT_DIRECT_MAP, PML4_SLOT_KERNEL_IMAGE,
};
use super::mapping_apply::{Installed, install_plan, map_large, map_large_uncached, map_page};
use super::mapping_plan::{MappingPlan, PERMS_DATA, PERMS_RODATA, PERMS_TEXT, Tag};
use super::mapping_transaction::Txn;
use super::ranges::{LARGE_PAGE, PAGE};
use super::segments::KernelSegments;
use super::table_walk::{ADDR_MASK, P, PS, RW, US};
use crate::d5_address_space::{FrameAlloc, PhysMem};
use crate::nebula_memory_contract::{PhysAddr, PhysicalMemory};
use crate::range::PhysRange;

/// Adds the kernel image segments (text RX, rodata R, data/bss RW) to the plan.
pub fn plan_image<const N: usize>(
    plan: &mut MappingPlan<N>,
    seg: &KernelSegments,
) -> Result<(), Error> {
    for (r, perms, tag) in [
        (seg.text, PERMS_TEXT, Tag::Text),
        (seg.rodata, PERMS_RODATA, Tag::Rodata),
        (seg.data, PERMS_DATA, Tag::Data),
    ] {
        let phys = seg.phys_of(r.start().get())?;
        plan.add(r.start().get(), r.len(), phys, perms, tag)?;
    }
    Ok(())
}

/// The transitional low identity mapping the existing kernel still depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdentityWindow {
    /// Exclusive physical end, a multiple of 2 MiB and at most `DIRECT_MAP_LIMIT`.
    pub limit: u64,
    /// The kernel image: never exposed through the window (it is reachable only at its
    /// high address, so text can never be written through an alias).
    pub exclude: PhysRange,
}

impl IdentityWindow {
    pub fn new(limit: u64, exclude: PhysRange) -> Result<Self, Error> {
        if limit == 0 || limit % LARGE_PAGE != 0 || limit > super::layout::DIRECT_MAP_LIMIT {
            return Err(Error::Unaligned);
        }
        Ok(Self { limit, exclude })
    }
}

/// Builds the template PML4 for `plan`. Returns the PML4 physical address.
pub fn build_template<M: PhysMem, F: FrameAlloc, const T: usize, const J: usize, const N: usize>(
    txn: &mut Txn<'_, M, F, T, J>,
    plan: &MappingPlan<N>,
) -> Result<(u64, Installed), Error> {
    let pml4 = txn.alloc_table()?;
    let installed = install_plan(txn, pml4, plan)?;
    for slot in [
        PML4_SLOT_DIRECT_MAP,
        super::layout::pml4_slot(KSTACK_AREA_BASE),
        PML4_SLOT_KERNEL_IMAGE,
    ] {
        let ea = pml4 + 8 * slot as u64;
        if txn.read(ea)? & P == 0 {
            let t = txn.alloc_table()?;
            txn.write_entry(ea, t | P | RW)?;
        }
    }
    Ok((pml4, installed))
}

/// Adds the transitional identity window under PML4 slot 0 of `pml4`.
pub fn add_identity_window<M: PhysMem, F: FrameAlloc, const T: usize, const J: usize>(
    txn: &mut Txn<'_, M, F, T, J>,
    pml4: u64,
    win: &IdentityWindow,
) -> Result<Installed, Error> {
    let mut out = Installed::default();
    let blocks = win.limit / LARGE_PAGE;
    for b in 0..blocks {
        let base = b * LARGE_PAGE;
        let block = PhysRange::new(base, base + LARGE_PAGE)?;
        if b != 0 && !block.overlaps(&win.exclude) {
            map_large(txn, pml4, base, base, PERMS_DATA)?;
            out.pages_2m += 1;
            continue;
        }
        // Block 0 (page 0 stays unmapped so a null dereference faults) and any block touching
        // the kernel image are mapped page by page, skipping the excluded frames.
        let mut pa = base;
        while pa < base + LARGE_PAGE {
            let skip =
                (b == 0 && pa == 0) || (win.exclude.start() < pa + PAGE && pa < win.exclude.end());
            if !skip {
                // K4's opt-in AP trampoline is executable but read-only; its parameters live
                // in the adjacent writable/NX page. The default U2 window remains NX.
                let perms = if cfg!(euk_smp) && pa == 0x8000 {
                    PERMS_TEXT
                } else {
                    PERMS_DATA
                };
                map_page(txn, pml4, pa, pa, perms)?;
                out.pages_4k += 1;
            }
            pa += PAGE;
        }
    }
    // K4 AP startup occurs after this root becomes active. Preserve the architectural
    // local-APIC window as a supervisor, NX, uncached 2 MiB MMIO mapping.
    const APIC_MMIO_BASE: u64 = 0xFEE0_0000;
    map_large_uncached(txn, pml4, APIC_MMIO_BASE, APIC_MMIO_BASE, PERMS_DATA)?;
    out.pages_2m += 1;
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelSpace {
    pub pml4: u64,
    pub installed: Installed,
    pub window: Installed,
}

/// Template + transitional window in one transaction-scoped build.
pub fn build_kernel_space<
    M: PhysMem,
    F: FrameAlloc,
    const T: usize,
    const J: usize,
    const N: usize,
>(
    txn: &mut Txn<'_, M, F, T, J>,
    plan: &MappingPlan<N>,
    win: &IdentityWindow,
) -> Result<KernelSpace, Error> {
    let (pml4, installed) = build_template(txn, plan)?;
    // D5 process roots inherit only PML4 slots 256..512. In SMP builds, keep the
    // privileged APIC registers in that shared kernel half for K4 shootdowns.
    #[cfg(euk_smp)]
    let installed = {
        let mut installed = installed;
        map_large_uncached(
            txn,
            pml4,
            crate::smp::local_apic::U2_LOCAL_APIC_MMIO_VIRT_BASE,
            crate::smp::local_apic::U2_LOCAL_APIC_MMIO_PHYS_BASE,
            PERMS_DATA,
        )?;
        installed.pages_2m += 1;
        installed
    };
    let window = add_identity_window(txn, pml4, win)?;
    Ok(KernelSpace {
        pml4,
        installed,
        window,
    })
}

/// The template invariant D5 relies on: lower half empty, upper-half entries supervisor tables.
pub fn check_template<M: PhysMem>(mem: &M, pml4: u64, has_window: bool) -> Result<(), Error> {
    for slot in 0..512u64 {
        let e = mem.read_u64(PhysAddr::new(pml4 + 8 * slot)?)?;
        if (slot as usize) < KERNEL_HALF_FIRST_SLOT {
            let allowed = has_window && slot == 0;
            if e != 0 && !allowed {
                return Err(Error::UserHalf);
            }
        } else if e & P != 0 {
            if e & US != 0 || e & PS != 0 || e & !ADDR_MASK & !(P | RW | (1 << 5) | (1 << 6)) != 0 {
                return Err(Error::UserPermission);
            }
        } else if e != 0 {
            return Err(Error::TableCorrupt);
        }
    }
    Ok(())
}

/// Copies of the kernel-half entries, for comparing two address spaces.
pub fn kernel_half_entries<M: PhysMem>(
    mem: &M,
    pml4: u64,
    out: &mut [u64; 256],
) -> Result<(), Error> {
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = mem.read_u64(PhysAddr::new(pml4 + 8 * (256 + i as u64))?)?;
    }
    Ok(())
}
