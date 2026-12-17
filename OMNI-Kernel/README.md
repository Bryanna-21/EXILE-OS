# OMNI Kernel Integration Tree

This directory is the migration workspace for consolidating the independently developed OMNI kernel foundations.

## Preserved source snapshots

- `OMNI-Kernel-Batch-7/`: Rust `no_std` scheduler/context-switch and syscall foundations.
- `OMNI-Kernel-Batch-8/`: x86-64 Multiboot image, descriptor tables, paging, timer, interrupt and optional ring-3 experiments.

The source files and batch manifests are copied byte-for-byte from their original experiment directories. The original experiment directories remain untouched. Batch manifests therefore continue to describe the copied source contents.

## Build entry point

From `OMNI-Kernel/OMNI-Kernel-Batch-8`, run:

```sh
scripts/build.sh
```

The existing Batch 8 script resolves Batch 7 as a sibling directory, which this layout preserves. It produces an ELF image using the documented host-target fallback unless an explicit bare-metal target is supplied.

## Validation status — deliberately conservative

- Batch 7 hosted tests are not proof of bare-metal execution.
- Batch 8's own manifest records that the image has not been booted and QEMU tests were not run.
- This consolidation is not a claim of a successful OMNI boot.
- The Batch 8 prototype is not yet the production kernel and has not replaced `ExileKernel/`.
- Serenity's root CMake and legacy `Kernel/` build path remain active until an independent OMNI boot path is verified.

## Migration rule

Do not delete or disable the legacy kernel, Exile boot integration, or existing ExileKernel runtime until the consolidated OMNI image has reproducible bare-metal-target build evidence, actual QEMU boot evidence, regression coverage, and an explicitly reviewed boot handoff.
