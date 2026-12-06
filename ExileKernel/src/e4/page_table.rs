//! Verified page operations over the F3 VM (F4).
//!
//! Each function performs exactly one F3 operation and then *re-reads the result*
//! through `translate`, so a success is only reported when the tables really show the
//! intended state. This is the only place F4 calls `map_4k`, `unmap_4k` and
//! `protect_4k`; there is no second mapping implementation.
use super::permissions::Protection;
use crate::e3::vm::{
    backend::PageTableMemory,
    frame_source::FrameSource,
    space::{MapOwnership, MappingRecord, PageTableVm, UnmappedPage, VmError},
    tlb::TlbInvalidator,
};
use crate::page_perms::Perms;

/// What `unmap_page` achieved. `cleanup_pending` is set when the page is unmapped and
/// invalidated but releasing a pruned table failed, which F3 reports as
/// `VmError::Table` *after* its commit point; the VM is `CleanupPending` and
/// `recover` finishes the job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnmapOutcome {
    pub page: UnmappedPage,
    pub cleanup_pending: bool,
}

pub fn record_for<F, B, T, const N: usize, const M: usize>(
    vm: &PageTableVm<F, B, T, N, M>,
    va: u64,
) -> Option<MappingRecord>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    vm.mappings().find(|r| r.virtual_address == va).copied()
}

pub fn map_page<F, B, T, const N: usize, const M: usize>(
    vm: &mut PageTableVm<F, B, T, N, M>,
    va: u64,
    pa: u64,
    perms: Perms,
    ownership: MapOwnership,
) -> Result<(), VmError>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    vm.map_4k(va, pa, perms, ownership)?;
    let t = vm.translate(va)?;
    if t.physical != pa || t.permissions != perms || t.page_size != 4096 {
        return Err(VmError::Malformed);
    }
    Ok(())
}

pub fn unmap_page<F, B, T, const N: usize, const M: usize>(
    vm: &mut PageTableVm<F, B, T, N, M>,
    va: u64,
) -> Result<UnmapOutcome, VmError>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    let before = record_for(vm, va);
    match vm.unmap_4k(va) {
        Ok(page) => {
            if vm.translate(va) != Err(VmError::NotMapped) {
                return Err(VmError::Malformed);
            }
            Ok(UnmapOutcome {
                page,
                cleanup_pending: false,
            })
        }
        // `Table` after the commit point: only believe it if the page is truly gone.
        Err(VmError::Table) => match (before, vm.translate(va)) {
            (Some(r), Err(VmError::NotMapped)) => Ok(UnmapOutcome {
                page: UnmappedPage {
                    virtual_address: r.virtual_address,
                    physical_address: r.physical_address,
                    permissions: r.permissions,
                    ownership: r.ownership,
                },
                cleanup_pending: true,
            }),
            _ => Err(VmError::Table),
        },
        Err(e) => Err(e),
    }
}

/// Changes one page's protection and returns the previous permissions.
pub fn protect_page<F, B, T, const N: usize, const M: usize>(
    vm: &mut PageTableVm<F, B, T, N, M>,
    va: u64,
    perms: Perms,
) -> Result<Perms, VmError>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    let previous = vm.protect_4k(va, perms)?;
    if vm.translate(va)?.permissions != perms {
        return Err(VmError::Malformed);
    }
    Ok(previous)
}

pub fn is_mapped<F, B, T, const N: usize, const M: usize>(
    vm: &PageTableVm<F, B, T, N, M>,
    va: u64,
) -> bool
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    vm.translate(va).is_ok()
}

/// Whether the VM's current protection for `va` is `prot` (read side of F4 policy).
pub fn protection_of<F, B, T, const N: usize, const M: usize>(
    vm: &PageTableVm<F, B, T, N, M>,
    va: u64,
) -> Result<Protection, VmError>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    vm.translate(va)
        .map(|t| Protection::from_perms(t.permissions))
}

/// Maps one 2 MiB borrowed leaf and verifies it through `translate`.
pub fn map_huge_page<F, B, T, const N: usize, const M: usize>(
    vm: &mut PageTableVm<F, B, T, N, M>,
    va: u64,
    pa: u64,
    perms: Perms,
) -> Result<(), VmError>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    vm.map_2m_borrowed(va, pa, perms)?;
    let t = vm.translate(va)?;
    if t.physical != pa || t.permissions != perms || t.page_size != crate::e3::vm::geometry::HUGE_2M
    {
        return Err(VmError::Malformed);
    }
    Ok(())
}

/// Unmaps one 2 MiB leaf; `Err(Table)` after the commit point is handled exactly as in
/// [`unmap_page`].
pub fn unmap_huge_page<F, B, T, const N: usize, const M: usize>(
    vm: &mut PageTableVm<F, B, T, N, M>,
    va: u64,
) -> Result<UnmapOutcome, VmError>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    let before = record_for(vm, va);
    let from = |r: MappingRecord| UnmappedPage {
        virtual_address: r.virtual_address,
        physical_address: r.physical_address,
        permissions: r.permissions,
        ownership: r.ownership,
    };
    match vm.unmap_2m(va) {
        Ok(r) => {
            if vm.translate(va) != Err(VmError::NotMapped) {
                return Err(VmError::Malformed);
            }
            Ok(UnmapOutcome {
                page: from(r),
                cleanup_pending: false,
            })
        }
        Err(VmError::Table) => match (before, vm.translate(va)) {
            (Some(r), Err(VmError::NotMapped)) => Ok(UnmapOutcome {
                page: from(r),
                cleanup_pending: true,
            }),
            _ => Err(VmError::Table),
        },
        Err(e) => Err(e),
    }
}
