# OMNI Kernel Integration Tree

This directory is the migration workspace for consolidating the independently developed OMNI kernel foundations. Original `Meta/Experiments/OMNI-Kernel-Batch-*` directories remain untouched.

## Preserved source snapshots

All tracked source files from Batches 2–11 are copied byte-for-byte. The original experiment directories remain untouched.

| Batch | Tracked files copied | Main focus |
|---|---:|---|
| 2 | 12 | Zig core interfaces, capabilities, IPC, memory and resources |
| 3 | 16 | Zig allocator, lifecycle, concurrency and revocation tests |
| 4 | 13 | Zig IPC endpoints, capabilities and wait/stress tests |
| 5 | 16 | Zig IPC, syscall, accounting and wait-queue foundations |
| 6 | 20 | Zig architecture/context/entry/scheduler foundations |
| 7 | 15 | Rust scheduler/context-switch and syscall foundations |
| 8 | 44+ | x86-64 Multiboot image, descriptor tables, paging, timer, interrupts, persistent PID 1, native child spawning and B18 bounded service supervision |
| 9 | 12 | Rust ABI and end-to-end conformance tests |
| 10 | 15 | Rust ABI, IRQ lock and transactional map foundations |
| 11 | 18 | Rust capabilities/IPC plus experimental architecture scripts |

The Zig batches and Rust batches remain separate build/test projects. Their presence together does not make them one unified kernel.

## Independent x86-64 build and boot evidence

Run from the repository root:

```sh
OMNI-Kernel/build.sh --out build/omni
```

The entry point requires `rustc`, `gcc`, `ld`, and the `x86_64-unknown-none` Rust target. It builds the Batch 8 x86-64 image with Batch 7 as its kernel library dependency. It does not invoke the Serenity CMake build.

The `OMNI Migration Validation` GitHub Actions workflow passed on the migration branch at commit `4e3a1d19206d577e0b22e78225e6b068651e1872`:

- Zig hosted regressions for Batches 2–6.
- Rust formatting, Clippy, and debug/release hosted tests for Batches 7–11.
- The independent root build-entry smoke test.
- Actual QEMU boot tests on `pc` and `q35`.

Important scope distinction: both QEMU jobs execute the Batch 8 image. The q35 runner reuses the Batch 8 QEMU test harness with the machine type changed to q35. These results establish boot evidence for the Batch 7+8 x86-64 image, not for Batch 11's capabilities/IPC syscalls or for a fully integrated all-batch kernel.

## Outstanding integration and integrity gates

- Batch 11 capability/IPC code builds and passes hosted tests but is not linked into the Batch 8 boot image.
- Batch 9 and 10 are Rust integration foundations; hosted regression does not establish ring-0 execution.
- The batch manifests contain entries for documentation files absent from the tracked source snapshots. Batch 11 has no tracked `manifest.json`; its verifier also expects additional documentation files that are absent. Preserve the original manifests rather than silently regenerating or weakening them.
- Batch 11's AArch64 boot source is not evidence of a built or booted ARM64 kernel.
- The root `CMakeLists.txt` still requires `CMAKE_SYSTEM_NAME=SerenityOS`; legacy `Kernel/` and Exile boot integration remain.
- `ExileKernel/` remains a separate independent Rust kernel and has not been replaced.

## Migration rule

Do not delete or disable the legacy kernel, Exile boot integration, or existing ExileKernel runtime until Batch 11 and the remaining kernel services are integrated behind a reviewed boot path, the resulting image has repeatable x86-64 QEMU regression evidence, and the Serenity build dependency has been removed and audited.
