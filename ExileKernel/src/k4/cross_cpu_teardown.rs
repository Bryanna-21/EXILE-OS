//! Reclamation gate: both per-CPU inactivity and remote TLB acknowledgement are mandatory.
use crate::e4::identity::SpaceHandle;

pub trait CrossCpuReclaimEvidence {
    fn inactive_on_every_cpu(&self, handle: SpaceHandle) -> bool;
    fn remote_tlb_acknowledged(&self, handle: SpaceHandle) -> bool;
}

/// Reclamation is permitted only after every CPU has stopped using the address space
/// and every required remote TLB invalidation has been acknowledged.
pub fn may_reclaim<E: CrossCpuReclaimEvidence>(evidence: &E, handle: SpaceHandle) -> bool {
    evidence.inactive_on_every_cpu(handle) && evidence.remote_tlb_acknowledged(handle)
}

pub const REQUIRES_REMOTE_TLB_ACK: bool = true;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e4::identity::SpaceTable;

    struct Evidence {
        inactive: bool,
        acknowledged: bool,
    }

    impl CrossCpuReclaimEvidence for Evidence {
        fn inactive_on_every_cpu(&self, _: SpaceHandle) -> bool {
            self.inactive
        }

        fn remote_tlb_acknowledged(&self, _: SpaceHandle) -> bool {
            self.acknowledged
        }
    }

    fn test_handle() -> SpaceHandle {
        let mut table = SpaceTable::<(), 1>::new();
        table.insert_with::<()>(|_| Ok(())).expect("test space insertion")
    }

    #[test]
    fn reclamation_requires_both_inactivity_and_remote_acknowledgement() {
        let handle = test_handle();
        assert!(!may_reclaim(
            &Evidence { inactive: false, acknowledged: false },
            handle
        ));
        assert!(!may_reclaim(
            &Evidence { inactive: true, acknowledged: false },
            handle
        ));
        assert!(!may_reclaim(
            &Evidence { inactive: false, acknowledged: true },
            handle
        ));
        assert!(may_reclaim(
            &Evidence { inactive: true, acknowledged: true },
            handle
        ));
        assert!(REQUIRES_REMOTE_TLB_ACK);
    }
}
