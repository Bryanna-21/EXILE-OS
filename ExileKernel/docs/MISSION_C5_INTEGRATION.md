# Mission C5 — SMP integration package

## Scope

This package updates the existing EUK SMP implementation and its integration points. It is intended for a dedicated branch based on the current `main`, not for extraction over a developer's active worktree.

The SMP path remains opt-in (`ExileKernel/scripts/build.py --smp`). The default uniprocessor build remains the default.

## Safety correction: AVX remains disabled

The interrupt entry wrapper in `src/arch/x86_64/entry.S` saves and restores x87/SSE state with `FXSAVE64`/`FXRSTOR64`. Those instructions do not preserve the upper halves of YMM registers. The previous FPU planner could enable AVX, which would allow an interrupted AVX-using context to be corrupted by interrupt-handler execution.

The FPU planner now deliberately selects only x87+SSE (`XCR0=0b11`) even when CPUID advertises AVX. AVX is deferred until interrupt entry has a correctly aligned, complete XSAVE/XRSTOR frame and tests cover YMM preservation. This is a safety restriction, not an assertion that AVX is unsupported by the processor.

## Test runner corrections

`test.py` now declares the actual A2 physical-frame allocator and the narrow
`e3::vm::frame_source` adapter path in its generated A2 host-test crate. This
allows `phys_handoff.rs` to compile its production receiver and allocator
integration test without importing the unrelated E3 page-table module tree.

`boot_test.py` now:
- checks SMP serial checkpoints in order, not merely for presence;
- writes the x2APIC refusal log into the x2APIC test output directory instead of the regular SMP directory.

## Validation requirements

Run from `ExileKernel/` with the pinned Rust 1.91.1 toolchain and the required GNU assembler/linker, GRUB rescue tooling, and QEMU installed:

```bash
python3 -m py_compile scripts/build.py scripts/test.py scripts/boot_test.py
python3 scripts/test.py
python3 scripts/boot_test.py
```

The boot suite includes the normal boot matrix, D3 checks, SMP 1/2/4-vCPU checks on `pc`, 2/4-vCPU checks on `q35`, and the unsupported-x2APIC refusal case. A successful run is required before claiming QEMU validation. Host tests alone are not boot validation.

The bare-metal build must use Rust 1.91.1 and `x86_64-unknown-none`. Do not set `EUK_ALLOW_UNPINNED_RUSTC=1` or `EUK_TARGET=host` for release validation.

## Supplied logs

The `logs/` files are supplied historical run outputs. They are retained as reference material only; they are not independently authenticated by this package and must not be described as fresh validation. The boot test runner regenerates logs under its selected output directory. Record the actual Rust, GCC/binutils, QEMU, GRUB, host OS, command line, exit code, and commit SHA alongside any newly generated validation bundle.

## Integration limitations

- AVX/AVX-512 state is intentionally not enabled.
- QEMU TCG success does not establish physical-hardware compatibility.
- x2APIC support must be tested on a CPU/emulator configuration that actually exposes x2APIC; the refusal test only proves safe refusal when unavailable.
- Review APIC MMIO mapping, interrupt routing, firmware MADT variations, and CPU hotplug assumptions before declaring production-ready SMP.
