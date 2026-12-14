# K2 Completion Status

**Repository:** `Bryanna-21/EXILE-OS`  
**Baseline:** `5e6593c70ba8c3b8286353722eafb296f526fbb3`  
**Branch:** `euk/k2-runtime-acceptance-completion`

## Accepted evidence already present

- K2 memory ownership/protection has dedicated host, no_std and QEMU validation.
- The E3 active-root test has prior QEMU `pc` and `q35` evidence, scoped to BSP-local CR3 and INVLPG behavior.
- K2 trap/scheduler has prior QEMU `pc` and `q35` evidence for exception entry, PIC/PIT IRQ, timer-driven scheduler preemption, thread switching, and x87/MXCSR isolation.
- The repository host-test harness (`scripts/test.py`) already compiles and executes the C3 IRQ/APIC/IOAPIC/ACPI/timer test crate, including the IOAPIC model-backed tests. The IOAPIC driver contains model-backed tests for MADT discovery, redirection-table programming, masked routing, vector/GSI ownership, unroute, handler registration rollback, ISA overrides, and local-APIC EOI dispatch.

## Acceptance gaps — do not mark K2 complete

1. **Real IOAPIC delivery is not demonstrated.** The current K2 QEMU matrix still does not create a MADT-derived hardware IOAPIC route, unmask a pin, observe the resulting hardware interrupt, and verify the local-APIC EOI for that route. The model-backed IOAPIC tests are not a substitute.
2. **Current-main rerun is outstanding.** Previous K2 runtime success is from run `49247101767` at candidate commit `4469ee7656c813342c8d6c991b5d90e91a0aa563`; it is not evidence for the present main baseline.
3. **Physical-hardware acceptance is outstanding.** No physical x86-64 test result is available; QEMU results must not be represented as hardware acceptance.
4. **K3 boundary remains separate.** K2 must not claim process isolation, ring-3 admission, or per-thread user address-space acceptance on behalf of K3.

## Implemented in this branch

- IOAPIC discovery now masks every redirection entry before publishing the controller. This prevents firmware-left enabled routes from delivering to vectors that EUK has not registered.
- Added a regression test that starts with firmware-enabled model routes and verifies every pin is masked while its vector fields remain intact.
- Added IOAPIC, IRQ and MADT sources to the K2 runtime manifest and CI path filters so future changes run the K2 runtime audit/matrix.

## Required next engineering work

- Add a BSP-only opt-in hardware IOAPIC self-test using the ACPI MADT topology and the already-mapped uncached IOAPIC window.
- Allocate a non-conflicting dynamic IRQ vector, register the handler before unmasking, program a safe fixed-destination route, trigger a real device/timer interrupt through the IOAPIC, and verify handler delivery plus local-APIC EOI.
- Ensure all error paths leave the route masked and release the handler/vector reservation.
- Add `pc` and `q35` QEMU coverage, preserving existing debug-exit conventions and the default boot path.
- Re-run the K2 memory and runtime workflows against this branch's PR base, plus the repository's existing host, no_std, lint, ABI, dependency and regression workflows.
- Record physical-hardware testing as outstanding until independently performed.

## Current disposition

**K2 is not complete and is not ready to merge.** Existing memory and scheduler evidence is retained; the missing hardware IOAPIC delivery path is the principal K2 runtime blocker. This status file deliberately prevents a green CI result from being mistaken for full K2 acceptance.
