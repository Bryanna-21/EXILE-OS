# U4 — Trap and fault readiness in the high-half kernel

Build: `python3 scripts/build.py --high-half --u4 [--u4-probe <name>]` (`--u4` implies the U3 stacks and the trap
assembly; it is rejected without `--high-half`, `--u4-probe` is rejected without `--u4`, and `--u4` cannot be combined
with `--hh-fault`. `--high-half --traps/--irq` stays rejected.)

## Boot sequence

1. U2 activates the kernel root and runs its probes (unchanged).
2. `u4_run` → `runtime::init(root, geometry)`:
   1. `Bringup::begin` requires an active, page-aligned kernel root.
   2. `RegionMap` is built from the linker-derived U2 segments and the U3 geometry.
   3. `TrapMemory` lists IDT, GDT, TSS and the four IST stacks by virtual address (from `traps::idt_layout`,
      `stacks::bsp_layout`).
   4. `handler_check::validate_table` checks the 256 handler addresses are non-null and inside kernel text.
   5. `live_check::verify_objects` walks the live tables for every page: present, supervisor, writable, NX.
      `handler_check::verify_executable` requires handler pages executable, not writable, not user.
   6. Only then `traps::init_bsp(u64::MAX)` loads GDT/TSS/IDT. `u64::MAX` disables the legacy identity-map bound, which a
      high-half image cannot satisfy; steps 3–5 are the stricter replacement and are mandatory beforehand.
   7. Post-check re-verifies the objects; `Bringup` reaches `Verified`; the diagnosis map is armed.
3. `int3` round-trips (`EUK: U4 breakpoint returned`), the optional probe runs, U3 self-test runs, `EUK: U4 selftest ok`.

## Fault report

After the unchanged C2 report of a **fatal** trap, one extra line is printed:
`EUK: U4 fault vec=0e err=0002 cr2=… rip=… rsp=… cause=<name> region=<name> rip-region=<name>[ slot=N]`.
Causes: null-dereference, user-address-from-kernel, non-canonical-address, write-to-text, write-to-read-only,
execute-non-executable, stack-overflow, guard-page-access, reserved-bit-violation, protection-violation, not-present,
double-fault, general-protection, other.

A guard hit is a *stack overflow* only if CR2 lies in a guard page **and** RSP lies in `[guard_start, guard_end]`;
otherwise it is a *guard-page-access* (wild pointer). On overflow the `#PF` gate (IST 0) faults again while pushing on the
exhausted stack and the CPU delivers `#DF` on its IST stack; CR2 still holds the first address, so the `#DF` path reads CR2
and classifies the same way.

## Limits (documented, not hidden)

* Single CPU; IF=0; all kernel faults remain fatal. No recovery.
* The four IST stacks are static `.bss` in the image and have **no guard pages**; an overflow of an IST stack is not
  detected by U4.
* U4 proves *mapping rights*, not that the CPU will accept the descriptors; that remains the C2 loader's validation.
* UEFI and SMP/IRQ builds do not use U4.
* Pinned 1.91.1, GitHub CI and real hardware have not been exercised from this session.
