# Nebula memory contract

This crate defines the shared no-std contract for physical frames, physical-memory access,
page permissions, and address-space operations. It is a boundary, not a second allocator or
page-table implementation.

## Current backend differences

- EUK D5 uses fallible `PhysMem` and `FrameAlloc` traits, 4 KiB page tables, owned versus
  borrowed mappings, transactional rollback, and process-owned address-space teardown.
- EUK H2 adds typed frame leases, owner identity, references, pins, and retryable release.
- OMNI Batch 8 uses a separate `FrameSource` and an infallible `PhysMem` mapper interface;
  its bitmap allocator currently manages only the first 1 GiB and its boot runtime serializes
  access on one CPU.
- OMNI paging delegates TLB invalidation to its caller. EUK's K3/K4 path has explicit active-CR3
  tracking and an acknowledged remote-shootdown reclamation gate.

These differences are semantic, not naming differences. In particular, the OMNI boolean release
result and infallible physical-memory methods cannot be treated as equivalent to EUK's richer
failure reporting without checked adapters.

## Migration order

1. Keep EUK D5 address-space ownership and K3/K4 shootdown semantics intact.
2. Adapt EUK H2 frame leases to the shared frame-provider contract without discarding lease
   identity, pins, or owner checks.
3. Adapt OMNI Batch 8's allocator and physical-memory mapper to the same contract, retaining
   explicit bounds and converting every failure into a typed error.
4. Route the canonical Nebula boot runtime through the selected adapters and run the full
   pc/q35 plus hosted/no-std regressions.
5. Retire the duplicate OMNI memory implementation only after behavioral parity is demonstrated.

No backend is selected as fully migrated by this contract-only milestone.
