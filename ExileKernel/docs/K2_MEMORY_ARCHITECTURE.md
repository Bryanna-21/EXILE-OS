# K2-MEM — Memory ownership and protection integration

## Scope

K2-MEM is the first implementation slice of K2. It integrates the existing H1/H2/H3 ownership
layers with the live U2 page-table root and U3 guarded-stack lifecycle. It does not introduce a
second physical allocator, page-table writer, or reclamation authority.

The supported hardware path remains x86-64, BSP-only, Multiboot, and explicitly selected with
`--high-half --u3`. The default Multiboot boot path is unchanged. UEFI, SMP, process address
spaces, and user-mode admission are outside this milestone.

## Ownership contract

1. H1 `FrameAllocator` is the sole physical-frame inventory and allocator.
2. H2 `H2Memory` is the authority for allocation identity, owner, lease, reference count, pin
   count, and release. A physical address alone is never proof of ownership.
3. H3 is a policy/coordinator layer over H2. It may schedule eligible releases but never frees
   physical frames directly.
4. U2 `TableFrames` tracks page-table frames acquired through the H2-backed
   `KernelFrames` adapter. U2 transaction journals restore overwritten entries before table
   frames are returned.
5. U3 owns each stack's H2 backing leases and uses U2's real page-table transaction machinery.
   Destroy unmaps stack pages, invalidates the local TLB, then releases backing frames. A failed
   release remains retryable and is not silently discarded.

## Live protection and reclamation path

U2 constructs a real four-level x86-64 root and verifies the resulting page tables rather than
trusting its mapping plan. The verification checks supervisor-only leaves, W^X, text/rodata/data
permissions, direct-map exclusions, and genuinely absent guard translations.

U3 uses the live U2 root to map writable, non-executable stack pages while leaving each guard
page absent. It exercises stack creation, destruction, slot reuse, stale/double-destroy rejection,
and outstanding-resource accounting. This is the live map/unmap/reclaim path delivered here;
it is deliberately not presented as a general user-process VM API.

## Failure semantics

- A mapping transaction either commits its page-table changes or restores journaled entries and
  returns only frames allocated by that transaction.
- If rollback cannot safely restore page-table state, potentially referenced frames are retained
  and the operation reports corruption; they are not freed speculatively. A quarantined create
  rollback may retain both the stack backing lease and page-table backing lease; accounting tests
  assert that both remain owned.
- Exhaustion and metadata exhaustion are explicit errors.
- A stale, foreign, or already-destroyed handle is rejected.
- Stack backing is released only after successful unmapping and TLB invalidation.
- A guard test succeeds only when the page-table walk reports not-present. A fault is not
  inferred from a plan or metadata record.

## Explicit limits

This milestone does not claim a general-purpose map/protect/unmap API for arbitrary regions,
remote TLB shootdown, SMP safety, ring-3 isolation, AArch64, or physical-hardware validation.
Those remain separate dependencies and evidence requirements. K2-TRAP and K2-SCHED must not be
started as active boot integrations until their predecessor contracts are independently proven.
