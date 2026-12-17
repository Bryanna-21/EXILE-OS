# OMNI Kernel Integration Tree

This directory is the migration workspace for consolidating the independently developed OMNI kernel foundations.

## Preserved source snapshots

All original batch files are copied byte-for-byte. Original experiment directories remain untouched.

| Batch | Files | Main focus |
|---|---:|---|
| 2 | 12 | Zig core interfaces, capabilities, IPC, memory and resources |
| 3 | 16 | Zig allocator, lifecycle, concurrency and revocation tests |
| 4 | 13 | Zig IPC endpoints, capabilities and wait/stress tests |
| 5 | 16 | Rust IPC, syscall, accounting and wait-queue foundations |
| 6 | 20 | Zig architecture/context/entry/scheduler foundations |
| 7 | 19 | Rust scheduler/context-switch and syscall foundations |
| 8 | 50 | x86-64 Multiboot image, descriptor tables, paging, timer, interrupts and optional ring-3 experiments |
| 9 | 12 | Rust ABI and end-to-end conformance tests |
| 10 | 15 | Rust ABI, IRQ lock and transactional map foundations |
| 11 | 18 | Rust capabilities/IPC plus experimental architecture build scripts |

Batch 7 and 8 are in the build-adjacent layout expected by the existing Batch 8 script. Other batches are preserved as source snapshots; this does not assert that Zig and Rust batches currently form one compatible build graph.

## Current build entry point

From `OMNI-Kernel/OMNI-Kernel-Batch-8`, run:

```sh
scripts/build.sh
```

The script currently supports a documented host-target fallback. A host-target build is not a verified bare-metal-target build and is not proof of bootability.

## Validation status

- Source consolidation only; copied source blobs are unchanged.
- Batch-level manifests and verify scripts remain with their source.
- No claim that every batch passes its own verifier or is integrated.
- Batch 8's own manifest records that the image has not been booted and QEMU tests were not run.
- No independently verified OMNI QEMU boot is established by this commit.
- The OMNI tree has not replaced ExileKernel or the legacy kernel build path.

## Migration rule

Do not delete or disable the legacy kernel, Exile boot integration, or existing ExileKernel runtime until OMNI has a reproducible bare-metal build, actual QEMU boot evidence, regression coverage, and an explicitly reviewed boot handoff.
