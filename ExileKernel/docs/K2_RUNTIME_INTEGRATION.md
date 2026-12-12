# K2-TRAP and K2-SCHED runtime integration

## K2-TRAP evidence

The existing x86-64 trap path is exercised only by explicit build flags. The QEMU matrix builds and boots:
- traps-only: GDT/TSS/IDT setup, exception entry and breakpoint return;
- IRQ: PIC remap, ACPI topology discovery, unhandled-vector storm containment, PIC/PIT timer delivery, handler registration, EOI and teardown;
- K2 MMIO: the explicit `--k2-trap` image maps only `0xFEC00000..0xFF000000` using two 2 MiB supervisor-RW, PWT+PCD, NX pages. The test verifies the local APIC window is reachable and that the ACPI HPET timer is selected and operational.

The local APIC driver is not started and IOAPIC redirection is not programmed in this milestone. IRQ delivery and EOI remain on the verified PIC path; the `--irq` case also proves the PIC/PIT fallback without the K2 MMIO extension. This does not claim APIC/IOAPIC interrupt routing.

## K2-SCHED integration

The new build flag is --k2-sched. It implies the existing D3 scheduler demo and C3 IRQ/trap path; it is never selected by the default build.

The timer IRQ handler:
1. increments the monotonic clock;
2. calls the existing scheduler tick/accounting path;
3. requests rescheduling without switching inside interrupt dispatch.

Threads reach preempt_point_irqsafe at explicit thread-context points after the interrupt has returned. The switch path uses the existing KernelSlot, scheduler, KThreadStacks, context-switch assembly and switch-completion protocol. Stack reclamation remains deferred until the incoming thread has completed the switch.

The QEMU test runs two CPU-bound workers. Their MXCSR control state is deliberately different (distinct rounding-control values); the FXSAVE64/FXRSTOR64 callbacks must preserve each thread's FPU state across timer-driven switches, and each worker checks its original control value after being switched out and resumed. The idle thread reaps terminated workers only after they are off-CPU, then masks/stops the timer and deregisters its IRQ handler.

## Safety and limitations

- No modification to Kernel/ or ExileKernel/src/kernel.rs.
- Default boot remains unchanged; K2-TRAP and K2-SCHED are explicit opt-in.
- Single BSP only. This does not claim SMP scheduling or remote reschedule IPIs.
- Preemption occurs at explicit thread-context points; arbitrary kernel instructions are not asynchronously switched at every timer interrupt.
- PIC remains the verified IRQ controller and PIT the verified fallback timer. K2 maps the standard APIC/IOAPIC/HPET MMIO windows and verifies HPET operation, but does not start the local APIC driver or program IOAPIC routes; APIC/IOAPIC interrupt routing and real-hardware support are not claimed.
- The scheduler test validates integer and x87/SSE control-state switching; it is not a user-mode process scheduler.

## Verification

Run audit_k2_runtime.py and test_k2_runtime_qemu.py. The dedicated workflow also runs Rust formatting, patch hygiene and protected-path checks.
