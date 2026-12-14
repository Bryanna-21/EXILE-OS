# K2 Completion Status

**Repository:** `Bryanna-21/EXILE-OS`
**Baseline:** `5e6593c70ba8c3b8286353722eafb296f526fbb3`
**Branch:** `euk/k2-runtime-acceptance-completion`

## Accepted evidence already present

- K2 memory ownership/protection has dedicated host, no_std and QEMU validation.
- The E3 active-root test has prior QEMU `pc` and `q35` evidence, scoped to BSP-local CR3 and INVLPG behavior.
- K2 trap/scheduler has prior QEMU `pc` and `q35` evidence for exception entry, PIC/PIT IRQ, timer-driven thread-context preemption points, thread switching, and x87/MXCSR isolation. That candidate does not validate the new IRQ-return switch or IOAPIC delivery paths.
- The repository host-test harness (`scripts/test.py`) already compiles and executes the C3 IRQ/APIC/IOAPIC/ACPI/timer test crate, including the IOAPIC model-backed tests. The IOAPIC driver contains model-backed tests for MADT discovery, redirection-table programming, masked routing, vector/GSI ownership, unroute, handler registration rollback, ISA overrides, and local-APIC EOI dispatch.

## Acceptance gaps — do not mark K2 complete

1. **Real IOAPIC delivery is not demonstrated.** This branch adds the MADT-derived hardware route and runtime assertion; acceptance remains pending until the updated `pc` and `q35` jobs pass. The model-backed IOAPIC tests are not a substitute.
2. **Current-main rerun is outstanding.** Previous K2 runtime success is from run `49247101767` at candidate commit `4469ee7656c813342c8d6c991b5d90e91a0aa563`; it is not evidence for the present main baseline.
3. **Physical-hardware acceptance is outstanding.** No physical x86-64 test result is available; QEMU results must not be represented as hardware acceptance.
4. **IRQ-return preemption is implemented but awaits QEMU evidence.** The common IRQ path now dispatches the timer, completes controller EOI, then invokes the scheduler preemption point while the interrupted thread's frame remains on its own kernel stack. Worker loops no longer contain explicit preemption points; the updated QEMU matrix must prove that both workers progress through IRQ-return switches.
5. **Per-CPU runtime acceptance is not demonstrated by K2.** The K2 QEMU matrix is BSP-only. Multi-CPU timer delivery and per-CPU scheduler behavior remain under K4/SMP acceptance.
6. **K3 boundary remains separate.** K2 must not claim process isolation, ring-3 admission, or per-thread user address-space acceptance on behalf of K3.

## Implemented in this branch

- IOAPIC discovery now masks every redirection entry before publishing the controller. This prevents firmware-left enabled routes from delivering to vectors that EUK has not registered.
- Added a regression test that starts with firmware-enabled model routes and verifies every pin is masked while its vector fields remain intact.
- Added IOAPIC, IRQ and MADT sources to the K2 runtime manifest and CI path filters so future changes run the K2 runtime audit/matrix.

## Implemented in this branch

- Added an opt-in BSP-only hardware IOAPIC self-test. It reads the ACPI MADT, validates mapped MMIO windows, enables the local xAPIC, probes and masks MADT-listed IOAPICs, registers the IRQ0 timer handler, programs the MADT ISA override route, then unmasks it.
- The self-test drives the PIT through the IOAPIC and requires at least five delivered interrupts. Each dispatch goes through the APIC controller, whose EOI path writes the local-APIC EOI register. The route is masked, unregistered and the controller disabled during teardown.
- Wired the test only into `--k2-trap`/`--k2-runtime`; ordinary `--irq` and `--k2-sched` profiles retain the existing PIC path.
- Added `pc` and `q35` QEMU assertions for the IOAPIC delivery success marker.

## Remaining engineering work

- Run the new hardware-delivery test on both QEMU machine types and repair any platform-specific failures without weakening the assertion.
- Re-run the K2 memory and runtime workflows, repository host tests, no_std checks, lint, ABI, dependency and regression workflows against this PR base.
- Re-run the K2 memory and runtime workflows against this branch's PR base, plus the repository's existing host, no_std, lint, ABI, dependency and regression workflows.
- Record physical-hardware testing as outstanding until independently performed.

## Current disposition

**K2 is not complete and is not ready to merge.** Existing memory and scheduler evidence is retained; the missing hardware IOAPIC delivery path is the principal K2 runtime blocker. This status file deliberately prevents a green CI result from being mistaken for full K2 acceptance.
