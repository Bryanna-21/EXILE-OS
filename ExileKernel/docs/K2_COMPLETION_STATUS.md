# K2 Completion Status

**Repository:** `Bryanna-21/EXILE-OS`  
**Baseline:** `5e6593c70ba8c3b8286353722eafb296f526fbb3`  
**Branch:** `euk/k2-runtime-acceptance-completion`

## Existing evidence retained

- K2 memory ownership/protection has dedicated host, no_std and QEMU evidence.
- E3 active-root mapping has prior QEMU `pc` and `q35` evidence, scoped to BSP-local CR3 and INVLPG behavior.
- The earlier K2 trap/scheduler candidate passed QEMU `pc` and `q35` for exception entry, PIC/PIT IRQ, timer-driven thread-context preemption points, thread switching, and x87/MXCSR isolation. That candidate predates the new IOAPIC and IRQ-return paths.
- The repository host-test harness (`scripts/test.py`) executes the C3 IRQ/APIC/IOAPIC/ACPI/timer test crate, including IOAPIC model tests for MADT discovery, redirection programming, masking, vector/GSI ownership, unroute, handler rollback, ISA overrides and local-APIC EOI dispatch.

## Implemented in this branch

1. IOAPIC discovery masks every redirection entry before publishing the controller, preventing firmware-left enabled routes from targeting unregistered vectors.
2. A regression test begins with firmware-enabled model routes and verifies all pins are masked without losing vector fields.
3. An opt-in BSP hardware self-test reads ACPI MADT topology, validates the uncached MMIO windows, enables the local xAPIC, registers the IRQ0 handler, programs the MADT ISA override through the IOAPIC, and unmasks the route.
4. The IOAPIC test drives PIT IRQ0 through the IOAPIC and requires at least five delivered interrupts. Each vector is dispatched through the APIC controller and acknowledged through local-APIC EOI. The route is masked, unregistered and the controller disabled during teardown.
5. The K2 scheduler now requests a switch from the common IRQ path after handler dispatch and controller EOI, before IRET. The interrupted thread's frame remains on its own kernel stack. Worker loops no longer contain explicit preemption points; the QEMU matrix requires the IRQ-return-preemption marker.
6. New hardware/scheduler activation remains opt-in through `--k2-trap`, `--k2-sched` and `--k2-runtime`. The ordinary boot path and PIC-only profile remain unchanged.
7. K2 runtime manifest, source audit, CI path filters, formatting checks and QEMU assertions cover the new sources and integration.

## Acceptance still outstanding

- **QEMU IOAPIC delivery and EOI:** the updated `pc` and `q35` QEMU jobs must pass the real MADT-derived PIT-to-IOAPIC route and repeated local-APIC EOI test.
- **IRQ-return scheduling:** the updated `pc` and `q35` QEMU jobs must prove both worker threads progress through the new interrupt-return switch path and preserve x87/MXCSR state.
- **Current-main validation:** the new K2 memory/runtime, host, no_std, lint, ABI, dependency and repository regression workflows must pass against this PR's immutable base.
- **Per-CPU runtime:** this K2 matrix is BSP-only. Multi-CPU timer delivery and scheduler behavior remain under K4/SMP acceptance and are not claimed here.
- **Physical hardware:** no physical x86-64 test result is available. Hardware acceptance remains outstanding; QEMU is not a substitute.
- **K3 boundary:** K2 does not claim process isolation, ring-3 admission or per-thread user address-space acceptance.

## Current disposition

**K2 is not complete and this PR is not ready to merge.** The new IOAPIC and IRQ-return paths are implemented but await fresh QEMU and repository CI evidence. Per-CPU runtime and physical-hardware acceptance remain explicitly outstanding.
