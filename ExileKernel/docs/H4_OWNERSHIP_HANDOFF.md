# H4 ownership handoff contract

## Exact transitions

1. VM Active → Teardown preflight: the consuming E3 method checks active state, healthy state, zero mappings, zero tracked data frames and zero outstanding cleanup obligations. A failed preflight returns the original VM.
2. Table Registered → BackendReleased: each backend unregister succeeds before its record is updated. A later failure returns the VM and store; previously detached records remain marked and are not detached twice.
3. Source Owned → Source Validated: every live H2FrameSource slot must correspond to exactly one TableStore FrameLease. Slot and generation must match; the physical address is checked only as a consistency field, never as authority.
4. H2 handle eligibility: H2 validates the full handle, including H2 instance and lease identity. H2 snapshot must report the configured owner, one reference, zero pins and one page.
5. Source Consumed → Handoff Owned: destructuring the consumed source moves its original &mut H2Memory and handle array. No handle clone, constructor or raw-address conversion is involved.
6. Handoff Owned → H3 Reclaimer Borrowed: H4 revalidates the batch, then constructs Reclaimer::new(&mut *memory, config). The source no longer exists, so its exclusive borrow has ended before H3's mutable reborrow begins.
7. H3 Registered → H3 Reclaimed or RollbackPending: registration failure returns the same handle in RegistrationFailure; H4 stores it in its pending slot. H3 release failure preserves H3 RollbackPending and H4 marks RecoveryPending. H4 calls H3 recover before retrying reclamation.

## Borrow proof

The E3 consuming API consumes PageTableVm<H2FrameSource<...>>. The table store consumes its source only after backend detach is complete and source validation succeeds. H2FrameSource::into_handoff_validated(self) destructures self, moving memory: &'m mut H2Memory out and moving each Option<H2FrameHandle> from its slot array. H4 receives the handoff by value, destructures it, then passes a fresh reborrow of that same reference to H3. Rust's exclusive-reference rules prevent any overlapping mutable borrow.

## Identity

The handoff preserves both generation domains: the E3 FrameLease source-slot index and source generation, plus the H2 handle slot, generation, lease ID and H2 instance ID. It also preserves the physical observation and page count. H4 records the E3 source slot/generation alongside the H2 identity; neither is reconstructed from a physical address. The H4 registry records identity metadata only; it is not an ownership token. H3 validates the actual handle and owner before accepting it.
