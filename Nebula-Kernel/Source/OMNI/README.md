# Nebula Kernel — staged OMNI integration source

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
| 8 | 41 | x86-64 Multiboot image, descriptor tables, paging, timer, interrupts, persistent PID 1, native child spawning and B18 bounded service supervision |
| 9 | 12 | Rust ABI and end-to-end conformance tests |
| 10 | 15 | Rust ABI, IRQ lock and transactional map foundations |
| 11 | 18 | Rust capabilities/IPC plus experimental architecture scripts |

The Zig batches and Rust batches remain separate build/test projects. Their presence together does not make them one unified kernel.

## Independent x86-64 build and boot

The default repository CMake configuration selects the independent OMNI kernel. The legacy Serenity C/C++ build is disabled by default and remains available only through the explicit `-DEXILE_ENABLE_LEGACY_SERENITY_BUILD=ON` opt-in.

The standalone build entry point is:

```sh
Nebula-Kernel/Source/OMNI/build.sh --out build/omni
```

It requires `rustc`, `gcc`, `ld`, and the `x86_64-unknown-none` Rust target. It builds the Batch 8 x86-64 image with Batch 7 as its kernel library dependency and links the Batch 10/11 integration libraries used by the native runtime. It does not invoke the Serenity CMake graph.

## B19 independent acceptance

Run the fail-closed acceptance gate from the repository root:

```sh
rustup target add x86_64-unknown-none
python3 Nebula-Kernel/Source/OMNI/scripts/acceptance.py --out build/omni-b19
```

B19 verifies the default CMake build and standalone OMNI build entry points, checks both outputs are little-endian ELF64 x86-64 images, and boots the complete Batch 8 acceptance matrix on both QEMU `pc` and `q35`. The matrix includes native-init, native-spawn, and B18 native-supervision. Missing QEMU/GRUB tools or a case that does not actually boot is a failure, not a skip. See [B19 acceptance details](docs/B19-ACCEPTANCE.md).

A B19 pass proves only this defined x86-64 build and runtime matrix. It does not establish that every batch is a unified production kernel.

## Remaining integration boundaries

- Batch 11's supervisor policy is connected to the Batch 8 runtime for B18 service supervision. This does not prove that the complete Batch 11 capability/IPC API surface is exposed as native syscalls.
- Batch 9 and Batch 10 remain hosted integration foundations; their hosted regression tests do not establish ring-0 execution.
- Some batch manifests refer to documentation files absent from the preserved source snapshots. Batch 11 has no tracked `manifest.json`, and its verifier expects additional documentation that is absent. Preserve original manifests; do not silently regenerate or weaken them.
- Batch 11's AArch64 boot source is not evidence of a built or booted ARM64 kernel.
- The OMNI CMake install phase is intentionally a no-op; no installable OS payload or complete userland image is claimed.
- B18 currently configures one service module statically. Dynamic manifest ingestion and general multi-service runtime topology are not claimed.
- The EUK source is staged alongside this tree under `Nebula-Kernel/Source/EUK/`; subsystem unification remains in progress.

## Migration rule

Do not delete or disable the legacy kernel, Exile boot integration, or existing ExileKernel runtime until the remaining services are integrated behind a reviewed boot path, the resulting image has repeatable hardware-emulation regression evidence, and the Serenity build dependency has been removed and audited. B19 acceptance alone does not authorize those changes.
