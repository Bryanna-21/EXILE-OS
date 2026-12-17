# OMNI Kernel Integration Tree

This directory preserves the OMNI kernel programme as a single integration workspace. Original experiment directories remain unchanged.

## Consolidated batches

- Batch 2: architecture-neutral core abstractions (Zig, hosted tests).
- Batch 3: capability lifecycle and revocation models (Zig, hosted tests).
- Batch 4: IPC channels and capability transfer (Zig, hosted tests).
- Batch 5: kernel-facing IPC/syscall contracts (Zig, hosted tests).
- Batch 6: scheduler, context-switch and syscall boundary models (Zig, hosted tests).
- Batch 7: Rust no_std scheduler and syscall foundations.
- Batch 8: x86-64 boot/image and low-level architecture prototype.
- Batch 9: hosted Rust integration of Batches 7 and 8.
- Batch 10: transactional mapping, IRQ-safe locking and syscall ABI layer.
- Batch 11: capability enforcement and channel IPC over the Rust foundations.

## Dependency layout

All batch directories are siblings so existing relative Cargo and Zig paths resolve without rewriting their original manifests. The copied files retain their original Git blob contents. The source experiment directories under `Meta/Experiments` are unchanged.

## Important limitations

The Zig Batches 2–6 are hosted models and test harnesses, not a bootable kernel. Rust Batches 9–11 are hosted integration crates; their manifests and reports do not establish a hardware or QEMU boot. Batch 8 is the only current low-level x86-64 image candidate, and its own evidence does not establish a successful QEMU boot.

Batch 10's recorded verification report contains a missing-file failure for `scripts/gen_manifest.py`; Batch 11 has no batch manifest in the source tree. These are retained as-is rather than silently repaired or presented as validated.

## Current status

This is source consolidation, not production integration. No batch is declared production-ready. `ExileKernel/`, the legacy Serenity `Kernel/`, the root Serenity CMake build path, and Exile boot integration remain untouched until a reproducible independent OMNI boot path and regression evidence exist.

## Repository completeness audit

The source snapshots were copied from the tracked repository tree, not reconstructed from package manifests. The following gaps remain visible:

- Batches 2–6 have manifests that list README/report/documentation and other files not present in their committed source directories. Their Zig source and test files are present, but the full original delivery bundles are not.
- Batch 9's manifest lists a README and several documents that are absent from its committed directory.
- Batch 10's verification report records a missing required-file failure; its committed directory does not contain all files required by its own verification script.
- Batch 11 has no committed `manifest.json` or full documentation set, although its verification script requires several documentation files.
- These omissions are not silently synthesized. The original manifests and scripts are preserved so the gaps remain auditable.

## Validation workflow

`.github/workflows/omni-migration-validation.yml` runs:
- Rust formatting, clippy, and debug/release hosted tests for Batches 7–11.
- Zig hosted tests for Batches 2–6 using Zig 0.15.2.
- Batch 8's actual QEMU boot-test matrix, requiring QEMU and GRUB tools.

A green repository-repair workflow is not a substitute for this validation workflow. A green QEMU job is required before claiming x86-64 boot success. The migration workflow builds with `x86_64-unknown-none` and boots all seven expected pass/fault cases on QEMU pc; q35 is also tested by the workflow. The host-target fallback is not equivalent to a verified `x86_64-unknown-none` build.
