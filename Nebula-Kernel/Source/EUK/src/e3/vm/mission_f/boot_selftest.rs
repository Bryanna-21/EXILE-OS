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
    /// A verification step failed AND removing the test mapping then failed: the
    /// mapping may still exist. The page's invalidation has been queued anyway.
    CleanupFailed,
    /// The unmap reported success but the address still translates.
    StillMapped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelfTestReport {
    pub virtual_address: u64,
    pub physical_address: u64,
    /// Verified: the address no longer translated after the unmap.
    pub mapping_count_after: usize,
    pub invalidations_deferred: usize,
}

/// Removes the test mapping after a failed verification step. The invalidation is
/// queued whether or not the unmap succeeded, because the mapping existed.
fn clean_up<const N: usize>(
    unmap: impl FnOnce(u64) -> Result<(), ()>,
    deferred: &mut DeferredTlb<N>,
    virtual_address: u64,
    original: SelfTestError,
) -> SelfTestError {
    let removed = unmap(virtual_address);
    deferred.defer_page(virtual_address);
    match removed {
        Ok(()) => original,
        Err(()) => SelfTestError::CleanupFailed,
    }
}

/// Run only against a VM instance that the caller has already established is inactive.
/// `physical_page` must be a valid borrowed page reserved for this test.
///
/// The supplied deferred queue is the caller's real queue: this helper does not
/// manufacture a temporary queue or imply that any hardware invalidation occurred.
/// Success is only reported after the address is shown NOT to translate any more.
pub fn exercise_inactive_mapping<const N: usize>(
    map: impl FnOnce(u64, u64, Perms) -> Result<(), ()>,
    mut translate: impl FnMut(u64) -> Result<u64, ()>,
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

    match translate(virtual_address) {
        Ok(value) if value == physical_page => {}
        Ok(_) => {
            return Err(clean_up(
                unmap,
                deferred,
                virtual_address,
                SelfTestError::Mismatch,
            ));
        }
        Err(_) => {
            return Err(clean_up(
                unmap,
                deferred,
                virtual_address,
                SelfTestError::Translate,
            ));
        }
    }

    if unmap(virtual_address).is_err() {
        // The mapping may still be installed: queue its invalidation regardless.
        deferred.defer_page(virtual_address);
        return Err(SelfTestError::Unmap);
    }
    deferred.defer_page(virtual_address);
    let mapping_count_after = if translate(virtual_address).is_ok() {
        return Err(SelfTestError::StillMapped);
    } else {
        0
    };
    let snapshot = deferred.snapshot();
    let count = if snapshot.full_flush_pending {
        0
    } else {
        snapshot.pages_pending
    };
    Ok(SelfTestReport {
        virtual_address,
        physical_address: physical_page,
        mapping_count_after,
        invalidations_deferred: count,
    })
}
