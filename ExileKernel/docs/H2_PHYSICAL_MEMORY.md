# EUK H2 — Physical-memory ownership layer

## Baseline and architecture

Built against `main` at `710e976d96b27bd6175009810027fad202512a13`. H1 remains the sole physical-frame inventory and allocator: `frame_alloc.rs` owns the sorted free ranges, allocation tokens, handoff accounting, and allocator audit. H2 does **not** add a second free list or infer RAM from physical addresses.

H2 adds a bounded ownership ledger above H1. Every H2 allocation is backed by an H1 `FrameToken`; the H2 handle contains a private lease identity, slot, generation, physical address, and page count. A separate lease table allows explicit `retain` calls without making handles cloneable. Releasing the final lease returns the H1 token only when no pins remain. A final lease released while pinned enters a pending-release state; the final `unpin` performs the physical release.

## Allocation policy

H2 delegates contiguous placement and power-of-two alignment to H1's address-ordered, metadata-aware first-fit allocator. H2 additionally enforces an exclusive physical-address ceiling. Since H1's free ranges are ordered, a first-fit allocation beyond a ceiling is rolled back and reported. This first delivery does not add a second search index or an arbitrary minimum-address search API.

All H2 metadata is fixed-capacity (`N` allocation slots and `N` lease slots), initialized inline, and requires no `alloc` or heap use. Exhaustion is explicit. Lease IDs and per-slot generations use checked arithmetic; exhausted slots are retired rather than wrapped.

## Ownership and VM adapters

`provider.rs` exposes page-table and kernel-mapping allocation. `page_table.rs` and `process.rs` provide owner-checked release paths. `e3/vm/h2_provider.rs` exposes the H2 lease interface to E3 mapping code; the integration script registers that adapter in `e3/vm/mod.rs`. The integration patch adds a boot-time allocate/validate/release self-check after H1 handoff. The existing E3 page-table implementation is not silently rewritten to store H2 handles: migrating every mapping record and address-space teardown path remains a follow-up integration item.

## Pinning and rollback

A non-cloneable `PinGuard` tracks pins independently from references. A frame with zero leases but outstanding pins cannot be returned to H1. `rollback.rs` provides bounded multi-allocation rollback and reports both the initiating allocation error and any rollback error; a failed rollback is not hidden.

## Diagnostics

Statistics combine H1's authoritative frame totals with H2 live allocation, lease, sharing, pin, and pending-release counts. `diagnostics.rs` writes to a caller-provided `core::fmt::Write` sink and does not allocate memory. `fragmentation.rs` reports the number of free ranges and largest free run from H1.

## Apply

Unzip this overlay at the repository root, then run:

```sh
python3 ExileKernel/scripts/apply_h2.py
python3 ExileKernel/scripts/audit_h2.py
python3 ExileKernel/scripts/test_h2.py
```

The apply script is idempotent and refuses to patch if its expected source anchors are missing or ambiguous.
