# OMNI Kernel Integration Tree

This directory contains the consolidated OMNI kernel batch projects and the independent x86-64 boot-test path. The batch projects remain separate crates/builds; their co-location does not yet make the entire operating system a unified kernel.

## Source inventory

The integration tree contains 178 tracked files across Batches 2–11. The requested Batches 2–6 and 9–11 subset contains 122 files:

| Batch | Files | Main focus |
|---|---:|---|
| 2 | 12 | Zig core interfaces and capability/IPC foundations |
| 3 | 16 | Zig lifecycle, allocator, concurrency and revocation |
| 4 | 13 | Zig IPC endpoints and capability transfer |
| 5 | 16 | Zig syscall, user-memory and wait foundations |
| 6 | 20 | Zig scheduler, context and architecture models |
| 7 | 15 | Rust scheduler, context switch and syscall entry |
| 8 | 41 | x86-64 boot image, paging, traps, timer and ring-3 |
| 9 | 12 | Rust ABI and end-to-end conformance |
| 10 | 15 | Rust ABI, IRQ locking and transactional map |
| 11 | 18 | Rust capability and IPC implementation |

Original `Meta/Experiments/OMNI-Kernel-Batch-*` source trees remain unchanged. The integration copies intentionally differ in five Batch 7 files, eight Batch 8 files, and one Batch 9 test file. Other manifest-listed source files checked for Batches 2–10 match their original Git blobs. Batch 11 has no tracked package manifest, so its original package checksums are not yet independently verifiable.

## Independent x86-64 build

Run from the repository root:

```sh
OMNI-Kernel/build.sh --out build/omni
```

The entry point requires `rustc`, `gcc`, `ld`, and the `x86_64-unknown-none` Rust target. It invokes the Batch 8 build pipeline without using the Serenity CMake toolchain. The opt-in `ring3` build links Batch 7, Batch 10, and Batch 11 into the boot image.

## Current verification

Check the [OMNI Migration Validation workflow history for this branch](https://github.com/Bryanna-21/EXILE-OS/actions/workflows/omni-migration-validation.yml?query=branch%3Amigration%2Fomni-batch11-cross-space-followup-2026-12-17) for the latest result. The most recent completed run at the time of this update passed all three jobs.

Verified:
- Zig hosted regressions for Batches 2–6.
- Rust formatting, Clippy, and hosted debug/release regressions for Batches 7–11.
- Independent OMNI build-entry smoke test.
- Actual QEMU `pc` and `q35` boot suites.
- The `ring3` QEMU case exercises two user address spaces, CPL3 syscalls, cross-space IPC send/receive, invalid-pointer denial, and capability cleanup.

This is QEMU evidence for the opt-in Batch 8 + Batch 11 integration path. It is not SMP, physical-hardware, ARM64, or complete-OS validation.

## Migration boundary

The repository-root `CMakeLists.txt` still requires `CMAKE_SYSTEM_NAME=SerenityOS`. The legacy `Kernel/` build, Exile boot integration, and separate `ExileKernel/` remain. OMNI does not yet replace the complete filesystem, device/driver, service-manager, and userspace environment.

Do not delete `Kernel/`, remove the root CMake build, or change the default boot path yet. A replacement top-level system build and boot path must first cover the functionality still supplied by the legacy system, then pass clean-checkout builds and repeatable QEMU regression.

The canonical migration audit, including source/documentation integrity findings and the remaining acceptance gates, is maintained in [EXILE-OS-DOCUMENTATION](https://github.com/Bryanna-21/EXILE-OS-DOCUMENTATION/blob/migration/omni-batch11-cross-space-followup-2026-12-17/Documentation/OMNI-Kernel/MIGRATION-STATUS-2026-12-17.md).
