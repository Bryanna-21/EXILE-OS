# K2-MEM file inventory

This integration slice intentionally reuses existing production mechanisms rather than cloning
them. Seven new files are limited to acceptance documentation, a source-contract audit, a QEMU
execution harness, a manifest, and an isolated GitHub Actions workflow.

Existing implementation under test:
- `src/frame_alloc.rs`: sole H1 physical allocator.
- `src/h2/`: H2 frame identity, leases, ownership, pinning and release.
- `src/h3/`: H3 eligibility, planning, recovery and reclamation coordination.
- `src/u2/`: real page-table construction, transactions, W^X and guard verification.
- `src/u3/`: live guarded stack mapping, unmapping, TLB invalidation and backing release.

No production kernel module graph, default boot entry, linker script, or protected `Kernel/`
content is changed by K2-MEM.
