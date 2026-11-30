//! Bounded self-test helper for an explicitly supplied inactive VM object.
//! It never loads CR3 and never changes the active bootstrap page tables.
use super::inactive_tlb::DeferredTlb;
use crate::page_perms::Perms;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfTestError {
    Map,
    Translate,
    Mismatch,
    Unmap,
}

pub struct SelfTestReport {
    pub virtual_address: u64,
    pub physical_address: u64,
    pub mapping_count_after: usize,
    pub invalidations_deferred: usize,
}

/// Run only against a VM instance that the caller has already established is inactive.
/// `physical_page` must be a valid borrowed page reserved for this test.
///
/// The supplied deferred queue is the caller's real queue: this helper does not
/// manufacture a temporary queue or imply that any hardware invalidation occurred.
pub fn exercise_inactive_mapping<const N: usize>(
    map: impl FnOnce(u64, u64, Perms) -> Result<(), ()>,
    translate: impl FnOnce(u64) -> Result<u64, ()>,
    unmap: impl FnOnce(u64) -> Result<(), ()>,
    deferred: &mut DeferredTlb<N>,
    virtual_address: u64,
    physical_page: u64,
    permissions: Perms,
) -> Result<SelfTestReport, SelfTestError> {
    if virtual_address & 0xfff != 0 || physical_page & 0xfff != 0 {
        return Err(SelfTestError::Map);
    }
    map(virtual_address, physical_page, permissions).map_err(|_| SelfTestError::Map)?;

    let translated = match translate(virtual_address) {
        Ok(value) => value,
        Err(_) => {
            unmap(virtual_address).map_err(|_| SelfTestError::Unmap)?;
            deferred.defer_page(virtual_address);
            return Err(SelfTestError::Translate);
        }
    };
    if translated != physical_page {
        unmap(virtual_address).map_err(|_| SelfTestError::Unmap)?;
        deferred.defer_page(virtual_address);
        return Err(SelfTestError::Mismatch);
    }

    unmap(virtual_address).map_err(|_| SelfTestError::Unmap)?;
    deferred.defer_page(virtual_address);
    let snapshot = deferred.snapshot();
    let count = if snapshot.full_flush_pending {
        0
    } else {
        snapshot.pages_pending
    };
    Ok(SelfTestReport {
        virtual_address,
        physical_address: physical_page,
        mapping_count_after: 0,
        invalidations_deferred: count,
    })
}
