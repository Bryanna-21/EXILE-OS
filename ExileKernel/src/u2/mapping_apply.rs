//! Mapping installation (U2): writes real PML4/PDPT/PD/PT entries through a `Txn`.
//!
//! Leaf entries are encoded by the existing `page_perms::x86_64_pte` (so its W^X, alignment
//! and NX rules apply unchanged). Intermediate entries are `P|RW` only: never user, never huge;
//! permissions are decided at the leaf. Installing into a slot that already holds a mapping is
//! an error, not an overwrite. Nothing here flushes a TLB: callers do that after activation.
use super::mapping_plan::MappingPlan;
use super::mapping_transaction::Txn;
use super::ranges::{page_aligned, LARGE_PAGE, PAGE};
use super::table_walk::{index, ADDR_MASK, P, PS, RW, US};
use super::Error;
use crate::d5_address_space::{FrameAlloc, PhysMem};
use crate::page_perms::{x86_64_pte, PermError, Perms};
use crate::virt_addr::VirtAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Installed {
    pub pages_4k: u64,
    pub pages_2m: u64,
}

fn pte_err(e: PermError) -> Error {
    match e {
        PermError::WriteExecute => Error::WriteExecute,
        PermError::Misaligned => Error::Unaligned,
        PermError::AddressOutOfRange => Error::PhysTooWide,
        PermError::NxUnavailable => Error::NoNx,
        PermError::Empty | PermError::ReadUnavailable => Error::NoRead,
    }
}

fn ensure_table<M: PhysMem, F: FrameAlloc, const T: usize, const J: usize>(
    txn: &mut Txn<'_, M, F, T, J>,
    table: u64,
    idx: u64,
) -> Result<u64, Error> {
    let ea = table + 8 * idx;
    let e = txn.read(ea)?;
    if e & P == 0 {
        let t = txn.alloc_table()?;
        txn.write_entry(ea, t | P | RW)?;
        return Ok(t);
    }
    if e & PS != 0 {
        return Err(Error::HugePage);
    }
    if e & US != 0 {
        return Err(Error::UserPermission);
    }
    Ok(e & ADDR_MASK)
}

/// Maps one 4 KiB page `va -> phys` under `root`.
pub fn map_page<M: PhysMem, F: FrameAlloc, const T: usize, const J: usize>(
    txn: &mut Txn<'_, M, F, T, J>,
    root: u64,
    va: u64,
    phys: u64,
    perms: Perms,
) -> Result<(), Error> {
    VirtAddr::new(va)?;
    if !page_aligned(va) || !page_aligned(phys) {
        return Err(Error::Unaligned);
    }
    let pte = x86_64_pte(phys, perms, true).map_err(pte_err)?;
    if perms.user {
        return Err(Error::UserPermission);
    }
    let mut t = root;
    for level in [3u32, 2, 1] {
        t = ensure_table(txn, t, index(va, level))?;
    }
    let ea = t + 8 * index(va, 0);
    if txn.read(ea)? & P != 0 {
        return Err(Error::AlreadyMapped);
    }
    txn.write_entry(ea, pte)
}

/// Maps one 2 MiB page `va -> phys` (used only by the transitional identity window).
pub fn map_large<M: PhysMem, F: FrameAlloc, const T: usize, const J: usize>(
    txn: &mut Txn<'_, M, F, T, J>,
    root: u64,
    va: u64,
    phys: u64,
    perms: Perms,
) -> Result<(), Error> {
    VirtAddr::new(va)?;
    if va & (LARGE_PAGE - 1) != 0 || phys & (LARGE_PAGE - 1) != 0 {
        return Err(Error::Unaligned);
    }
    if perms.user {
        return Err(Error::UserPermission);
    }
    let pte = x86_64_pte(phys, perms, true).map_err(pte_err)? | PS;
    let mut t = root;
    for level in [3u32, 2] {
        t = ensure_table(txn, t, index(va, level))?;
    }
    let ea = t + 8 * index(va, 1);
    if txn.read(ea)? & P != 0 {
        return Err(Error::AlreadyMapped);
    }
    txn.write_entry(ea, pte)
}

/// Maps one 2 MiB supervisor MMIO page with write-through and cache-disable set.
/// The cache attributes are mandatory for local-APIC register accesses.
pub fn map_large_uncached<M: PhysMem, F: FrameAlloc, const T: usize, const J: usize>(
    txn: &mut Txn<'_, M, F, T, J>,
    root: u64,
    va: u64,
    phys: u64,
    perms: Perms,
) -> Result<(), Error> {
    const PWT: u64 = 1 << 3;
    const PCD: u64 = 1 << 4;
    VirtAddr::new(va)?;
    if va & (LARGE_PAGE - 1) != 0 || phys & (LARGE_PAGE - 1) != 0 {
        return Err(Error::Unaligned);
    }
    if perms.user {
        return Err(Error::UserPermission);
    }
    let pte = x86_64_pte(phys, perms, true).map_err(pte_err)? | PS | PWT | PCD;
    let mut t = root;
    for level in [3u32, 2] {
        t = ensure_table(txn, t, index(va, level))?;
    }
    let ea = t + 8 * index(va, 1);
    if txn.read(ea)? & P != 0 {
        return Err(Error::AlreadyMapped);
    }
    txn.write_entry(ea, pte)
}

/// Installs every mapping of a validated plan, page by page.
pub fn install_plan<M: PhysMem, F: FrameAlloc, const T: usize, const J: usize, const N: usize>(
    txn: &mut Txn<'_, M, F, T, J>,
    root: u64,
    plan: &MappingPlan<N>,
) -> Result<Installed, Error> {
    let mut out = Installed::default();
    for m in plan.iter() {
        let n = m.virt.len() / PAGE;
        for i in 0..n {
            let off = i * PAGE;
            map_page(txn, root, m.virt.start().get() + off, m.phys + off, m.perms)?;
            out.pages_4k += 1;
        }
    }
    Ok(out)
}
