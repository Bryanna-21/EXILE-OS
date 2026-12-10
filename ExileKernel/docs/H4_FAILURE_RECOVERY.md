# H4 failure and recovery

- Preflight failure: the original VM is returned unchanged. No handle has moved.
- TLB invalidation failure: the original VM is returned; no backend table is detached.
- Backend detach failure: the original VM and backend are returned. Every prior successful detach is recorded as BackendReleased; retry skips those records and resumes.
- H2 source preflight failure: no source slot or handle has moved; the VM/store is returned.
- H3 registration failure: H3 returns the same handle in RegistrationFailure. H4 stores it in the matching pending slot and can retry.
- H3 reclamation failure: H3 keeps the handle and RollbackPending state. H4 records RecoveryPending and calls H3 recover before retrying.
- Repeated completion: H4's Complete state makes a repeated reclaim_all call a no-op. The E3 VM itself is consumed, so a second handoff cannot be issued from the same VM value.
- D5: excluded because its FrameAlloc/PhysMem destruction path lacks a genuine H2 handle transfer capability. No address adapter exists.
