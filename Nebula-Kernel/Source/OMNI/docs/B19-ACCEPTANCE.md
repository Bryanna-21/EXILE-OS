# OMNI B19 — Independent Boot and Runtime Acceptance

## Purpose

B19 establishes a repeatable acceptance gate for the independent OMNI x86-64 image. It verifies the default repository build entry points and boots the complete existing Batch 8 acceptance matrix on both QEMU `pc` and `q35`.

B19 is an acceptance and evidence milestone. It does not introduce a new syscall ABI, scheduler policy, process model, service manager, filesystem, or boot protocol.

## Reproducible command

From the repository root, install the pinned bare-metal Rust target and QEMU/GRUB build tools, then run:

```sh
rustup target add x86_64-unknown-none
python3 Nebula-Kernel/Source/OMNI/scripts/acceptance.py --out build/omni-b19
```

The required host tools are `rustc`, `gcc`, `ld`, `objcopy`, `cmake`, and `python3`. The QEMU stages additionally require `qemu-system-x86_64`, `grub-mkrescue` (or `grub2-mkrescue`), `xorriso`, and the GRUB/mtools packages used by the existing Batch 8 runner.

The gate is fail-closed. Missing tools, a missing Rust target, a failed build, a missing boot, an unexpected transcript, or a QEMU runner result of NOT RUN fails acceptance. A transcript-matcher self-test is not accepted as a boot result.

## Acceptance stages

1. **Toolchain and target:** require the x86-64 bare-metal Rust target and all build tools.
2. **Default CMake path:** configure and build the repository without enabling the legacy Serenity build. Verify that CMake selects the OMNI ring-3 image.
3. **Standalone OMNI path:** invoke `Nebula-Kernel/Source/OMNI/build.sh` directly and verify that it independently produces the same ring-3 ELF64 x86-64 target.
4. **Image identity:** validate ELF magic, ELF64 class, little-endian encoding, and `EM_X86_64` machine identity for both produced images.
5. **QEMU pc:** boot every existing Batch 8 case: base, ring3, preempt, expected fault cases, native-init, native-spawn, and native-supervision.
6. **QEMU q35:** repeat the same complete case matrix through the Batch 11 q35 wrapper, which changes only the QEMU machine type.
7. **Acceptance record:** write `b19-acceptance.txt` in the selected output directory with the passed stages and explicit remaining limitations.

Both QEMU stages use the real boot runner and compare serial output and debug-exit status against checked-in expected transcripts. Each stage builds the requested image variant with `x86_64-unknown-none`; it does not substitute hosted execution for a boot.

## What a pass establishes

- The repository's default CMake path selects and builds the independent OMNI ring-3 image with the legacy Serenity build option disabled.
- The standalone OMNI entry point builds the x86-64 bare-metal image without invoking the Serenity CMake graph.
- The existing Batch 8 boot, privilege-transition, preemption, fault-reporting, persistent PID 1, native child-spawn, and B18 service-supervision cases pass on both QEMU machine types.
- The same expected serial transcripts and exit contracts are enforced on `pc` and `q35`.

## Explicit limits

- Batch 9 and Batch 10 remain hosted integration foundations; B19 does not claim their APIs execute in ring 0.
- The Batch 11 supervisor policy is exercised by B18 through the native service-supervision path. B19 does not claim that every Batch 11 capability/IPC API is exposed as a native syscall.
- The existing Batch 11 AArch64 source is not a built or booted ARM64 kernel.
- The OMNI CMake install phase remains a no-op; this milestone does not create a distributable OS disk image or complete userland.
- B18 currently supervises one statically configured service module. B19 does not claim dynamic service manifests or general multi-service topology.
- This gate does not replace ExileKernel, remove the legacy source tree, modify `Kernel/`, or authorize a production boot-path switch.

A B19 pass is therefore evidence for the defined independent x86-64 OMNI build and runtime matrix only. Broader integration and platform claims require their own implementation and acceptance evidence.
