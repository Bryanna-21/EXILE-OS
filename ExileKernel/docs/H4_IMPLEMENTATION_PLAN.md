# H4 implementation plan

1. Add read-only H2 ownership snapshots. They expose identity, owner, reference count and pin count without granting release authority.
2. Add a consuming H2FrameSource handoff preflight. It checks source-slot coverage, duplicate slots, generations, handle validation, owner, page count, references and pins.
3. Add TableStore backend detachment that persists per-record BackendReleased state and returns the store on failure.
4. Add a consuming PageTableVm handoff. It refuses mappings, tracked data frames, poisoned state and outstanding obligations; it flushes the local TLB before backend detachment.
5. Add H4 bounded registry, lifecycle, validation, transaction and diagnostic modules.
6. Transfer genuine handles into the existing H3 Reclaimer and retain RegistrationFailure handles for retry.
7. Reclaim only through H3; use H3 recovery for RollbackPending.
8. Keep D5 disabled and document its FrameAlloc/PhysMem incompatibility.
9. Validate through the pinned host harness, static audits, no_std H4 kernel build and default kernel build.
