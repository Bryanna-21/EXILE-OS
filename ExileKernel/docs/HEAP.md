# EUK Kernel Heap

## Status and scope

The initial kernel heap is a fixed-capacity, `no_std`, first-fit allocator over one contiguous writable virtual region. The region is acquired from Mission D's persistent `FrameAllocator`; the heap does not maintain a second physical-memory free list.

The current boot integration is deliberately BSP-only. It establishes a 32-page (128 KiB) bootstrap heap after the physical handoff and audits it before the boot path continues. There is no heap expansion, page-table manipulation, SMP locking, interrupt-context allocation, or Rust global allocator activation in this mission.

## Ownership layers

1. `FrameAllocator` owns physical frames and issues a non-wrapping `FrameToken`.
2. `heap_backing::acquire` obtains one contiguous frame run, asks a `PhysicalMapper` for a writable permanent direct-map alias, and rolls the token back if mapping fails. Temporary mappings are unsupported because this interface has no unmap handle.
3. `BackingRegion` retains the frame token, mapping pointer, byte length, and release state. The kernel retains this object in static storage for the heap's lifetime.
4. `Heap<F, A>` owns only subranges within the mapped region. Its fixed metadata arrays are stored in the heap object, not inside allocated memory.

Physical addresses are not dereferenced directly. The only boot mapper currently supplied is `IdentityMapper`. Its unsafe constructor is used only because the existing bootstrap page tables identity-map the first GiB; the physical allocator is already bounded to that same ceiling. The mapper rejects ranges outside that bound. This is a bootstrap mapping contract, not a general virtual-memory facility. Mission F must introduce explicit mapping handles and teardown/rollback before temporary page-table mappings, heap expansion, or higher-half memory management.

## Initialization

The kernel preserves the existing order:

1. Validate and normalize the boot memory map.
2. Process reservations and initialize the early allocator.
3. Audit the early allocator.
4. Hand remaining usable ranges to the persistent Mission D frame allocator.
5. Audit the frame allocator.
6. Acquire 32 contiguous pages from that allocator.
7. Validate and establish the bootstrap identity mapping.
8. Initialize the fixed-capacity heap and audit its invariants.
9. Perform a bounded allocation/write/deallocation self-test.
10. Continue the existing boot path.

Any frame acquisition or mapping error stops boot. If heap initialization fails before accepting the region, the backing token is explicitly returned. The heap is not exposed before its backing and audit succeed.

## Allocation strategy and metadata

- Deterministic lowest-address first-fit.
- Variable-size requests and power-of-two alignment from `core::alloc::Layout`.
- Zero-sized layouts consume one byte internally while preserving the requested size in the token.
- Free extents split into prefix and suffix fragments.
- Deallocation inserts extents in address order and coalesces adjacent neighbours.
- Fixed free-extent and live-allocation metadata capacities; exhaustion is an explicit error.
- Allocation tokens include a monotonically increasing generation that is preserved across heap shutdown/reinitialization. After generation `u32::MAX` is issued, future allocation fails closed rather than wrapping.
- Reallocation is allocate-copy-free with a metadata snapshot: every failure restores the original allocator state and keeps the old token live.

The allocator exposes a live-token-validated pointer lookup. Deallocation rejects invalid, stale, duplicate, and mismatched tokens. All address, size, alignment, and accounting calculations use checked arithmetic. `audit` verifies range bounds, alignment, disjoint ownership, and byte conservation.

## Backing release and expansion

The initial kernel does not expand. A `BackingRegion` can return its frames only after `Heap::shutdown` proves that no live allocations remain. The backing record is retained until that operation succeeds. Mapping failure during acquisition rolls back the physical token. A failed physical release attempts to restore the empty heap over its still-owned mapping.

No frame is returned while any heap allocation is live. Do not discard the `BackingRegion` ownership record. The current boot path keeps it in static storage and does not release it.

## Global allocator policy

Rust's `GlobalAlloc` is intentionally **not implemented or enabled**. The kernel does not yet have a validated allocation-error/panic policy for arbitrary global allocation, recursive-allocation protection, or a synchronization primitive appropriate to all execution contexts. The internal heap API is available for explicitly controlled BSP use only.

## Concurrency and interrupt restrictions

The heap is not SMP-safe. All current accesses occur during single-CPU BSP boot, before AP startup and scheduler activation. Callers must serialize access. Allocations from interrupt handlers are prohibited. A future lock must address same-CPU interrupt re-entry and lock ordering; a plain spinlock is not sufficient evidence of interrupt safety.

## Security assumptions and failure behavior

- The bootloader's memory map and the bootstrap identity-map setup are trusted only after the existing validation path.
- The identity mapper is unsafe by contract and is bounded to the bootstrap map.
- The backing region must remain mapped, writable, exclusive, and alive for every heap access. The current direct-map contract deliberately does not support temporary mappings or unmapping individual regions.
- Metadata exhaustion, invalid ownership tokens, overflow, mapping failure, and invariant failures are returned as errors or stop boot; they are not silently ignored.
- No claim is made about SMP, interrupt safety, heap expansion, arbitrary virtual mappings, or global allocation.

## Validation

The integration patch adds both heap modules to the existing A2 shared host-test and no_std compile crate. Tests cover alignment and splitting, allocation failure state preservation, stale/double-free rejection, reallocation copying and rollback under metadata exhaustion, stale-token rejection across shutdown/reinitialization, backing-release rollback, invalid mapping alignment, metadata exhaustion, shutdown with live allocations, deterministic fragmentation stress and full recovery, generation exhaustion, backing acquisition, mapping-failure rollback, and frame ownership release.

The `scripts/test.py` integration patch adds the heap modules to the A2 host-test and no_std crate. `scripts/build.py` needs no edit: it compiles the module tree declared by `src/kernel.rs`. Validation evidence must be reported from actual execution; a source addition or successful GitHub write is not a test result.
