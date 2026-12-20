# EUK B-series memory management

## Scope

The B-series consolidates the existing physical-memory and virtual-memory
foundations. It is not a second allocator and does not replace the later H-series,
F-series, or U-series layers.

### B1 — physical memory

The five B1 source files are:

- `src/frame_alloc.rs` — H1's authoritative bounded physical-frame allocator.
- `src/phys_handoff.rs` — transactional transfer from the early allocator.
- `src/heap.rs` — bounded kernel heap.
- `src/page_perms.rs` — page permission validation and W^X policy.
- `src/virt_addr.rs` — checked canonical virtual-address primitives.

The shared kernel boot tail reserves and normalizes the boot memory map, transfers
remaining usable pages into H1, audits the allocator, runs the H2 ownership
self-check, then acquires and initializes heap backing. The backing token is kept
alive for the heap lifetime. Heap initialization failure attempts to return the
uninitialized backing.

### B2 — virtual memory

The 15 B2 core files are in `src/e3/vm/`. E3 owns the single page-table mapping
implementation. It provides checked geometry and entries, transactional mapping,
translation, unmapping, a page-table ownership ledger, and recovery obligations.
The H2-backed `H2FrameSource` adapter validates generation-bound H2 handles and
retains a handle if H2 refuses release. F4 layers address-space policy over E3
rather than introducing a competing page-table implementation.

The current TLB invalidation contract is local-CPU only. It must not be described
as SMP shootdown support.

## Kernel integration boundaries

- H1 is the only physical-frame allocator.
- H2 supplies ownership identity, references, pins, and lifecycle checks.
- H3 is compiled but is not called from the default boot path.
- E3/F4 are compiled and host-tested; the F3 hardware-backed inactive-root test is
  explicitly opt-in and verifies that CR3 remains unchanged.
- U2 high-half activation is separately opt-in. It is not enabled by the default
  boot path.
- The default boot path is preserved; this B-series validation does not authorize
  an experimental CR3 transition or an SMP TLB-safety claim.

The E3/H2 adapter is exercised with the real VM engine and H2 ownership layer in
host tests. The opt-in F3 hardware self-test currently uses the H1 allocator-backed
frame source; it is not evidence that a live H2-backed E3 root has been activated.
No such activation is claimed here.

## Validation ladder

Run:

```sh
python3 Nebula-Kernel/Source/EUK/scripts/audit_b_memory.py
python3 Nebula-Kernel/Source/EUK/scripts/test_b_memory.py
```

The ladder runs the focused B1/B2 suite and the existing repository suites for
physical handoff, H2 ownership, H3 reclamation, E3/F4 virtual memory, and U2.
Run native builds and QEMU boot tests separately; a host-test pass is not a boot
claim.
