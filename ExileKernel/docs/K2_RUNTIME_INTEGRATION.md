# K2-TRAP and K2-SCHED runtime integration

## K2-TRAP evidence

The existing x86-64 trap path is exercised only by explicit build flags. The QEMU matrix builds and boots:
- traps-only: GDT/TSS/IDT setup, exception entry and breakpoint return;
- IRQ: PIC remap, ACPI topology discovery, PIC fallback when APIC MMIO is outside the bootstrap map, unhandled-vector storm containment, timer delivery, handler registration, EOI and teardown.

The test deliberately does not claim operational APIC/IOAPIC routing. The current bootstrap identity map does not cover the APIC/IOAPIC MMIO windows, so the verified single-BSP path selects PIC/PIT. APIC MMIO mapping and multi-controller routing remain explicit follow-up work, not hidden behind a successful PIC test.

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
- Default boot remains unchanged; K2-SCHED is explicit opt-in.
- Single BSP only. This does not claim SMP scheduling or remote reschedule IPIs.
- Preemption occurs at explicit thread-context points; arbitrary kernel instructions are not asynchronously switched at every timer interrupt.
- PIC/PIT is the verified fallback. APIC/IOAPIC MMIO mapping and real-hardware routing are not claimed.
- The scheduler test validates integer and x87/SSE control-state switching; it is not a user-mode process scheduler.

## Verification

Run audit_k2_runtime.py and test_k2_runtime_qemu.py. The dedicated workflow also runs Rust formatting, patch hygiene and protected-path checks.
