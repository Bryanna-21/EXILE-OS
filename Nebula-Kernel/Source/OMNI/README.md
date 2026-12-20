# OMNI Kernel Integration Source

This directory contains the staged OMNI implementation used by Nebula's current x86-64 boot candidate. It is source under the Nebula tree, not a second public kernel root.

## Preserved batches

| Batch | Tracked files | Main focus |
|---|---:|---|
| 2 | 12 | Zig core interfaces, capabilities, IPC, memory and resources |
| 3 | 16 | Zig allocator, lifecycle, concurrency and revocation tests |
| 4 | 13 | Zig IPC endpoints, capabilities and wait/stress tests |
| 5 | 16 | Zig IPC, syscall, accounting and wait-queue foundations |
| 6 | 20 | Zig architecture/context/entry/scheduler foundations |
| 7 | 15 | Rust scheduler/context-switch and syscall foundations |
| 8 | 41 | x86-64 Multiboot image, descriptor tables, paging, timer, interrupts, native child spawning and service supervision |
| 9 | 12 | Rust ABI and end-to-end conformance tests |
| 10 | 15 | Rust ABI, IRQ lock and transactional map foundations |
| 11 | 18 | Rust capabilities/IPC and experimental architecture scripts |

The Zig batches and Rust batches remain separate build/test projects. Their presence together does not make them one source-level kernel. The canonical scheduler policy and dispatcher live under `Nebula-Kernel/Core/Scheduler`; OMNI compatibility adapters are validated separately.

## Public build entry

The repository root CMake target invokes `Nebula-Kernel/build.sh`. That entry delegates to this staged OMNI build implementation while the final boot/runtime integration remains in progress.

The direct OMNI build command is:

```sh
Nebula-Kernel/Source/OMNI/build.sh --out build/omni
```

It requires `rustc`, `gcc`, `ld`, and the `x86_64-unknown-none` Rust target. Batch 8 is built with Batch 7 as its kernel library dependency and links the Batch 10/11 integration libraries used by the native runtime.

## B19 acceptance

Run the fail-closed acceptance gate from the repository root:

```sh
rustup target add x86_64-unknown-none
python3 Nebula-Kernel/Source/OMNI/scripts/acceptance.py --out build/omni-b19
```

B19 verifies the root CMake build and staged OMNI build entry points, checks the outputs are little-endian ELF64 x86-64 images, and boots the Batch 8 acceptance matrix on QEMU `pc` and `q35`. Missing QEMU/GRUB tools or a case that does not actually boot is a failure, not a skip. See [B19 acceptance details](docs/B19-ACCEPTANCE.md).

A B19 pass proves only this defined x86-64 build and runtime matrix. It does not establish that every batch is a unified production kernel.

## Remaining integration boundaries

- Batch 11 supervisor policy is connected to the Batch 8 runtime for dependency-aware shutdown. This does not prove that the complete Batch 11 capability/IPC API surface is exposed as native syscalls.
- Batch 9 and Batch 10 remain hosted integration foundations; hosted regression tests do not establish ring-0 execution.
- Some batch manifests refer to documentation absent from the preserved source snapshots. Preserve manifests and do not weaken their verifiers.
- Batch 11 AArch64 boot source is not evidence of a built or booted ARM64 kernel.
- The OMNI CMake install phase is a no-op; no installable OS payload or complete userland image is claimed.
- The native runtime remains bounded and statically configured; unrestricted dynamic service manifests are not claimed.
- EUK source is preserved under `Nebula-Kernel/Source/EUK`; shared scheduling work is under `Nebula-Kernel/Core/Scheduler`. The remaining canonical memory, trap/syscall, process and boot integration is tracked in `Nebula-Kernel/CONSOLIDATION.json`.

## Retirement rule

The original root-level source copies and historical OMNI experiment copies are redundant staging artifacts. They may be retired only after all active build scripts, workflows, audits and package verifiers target the Nebula paths and the full hosted/no_std/QEMU regression gates pass. The staged Nebula source itself must remain intact.
