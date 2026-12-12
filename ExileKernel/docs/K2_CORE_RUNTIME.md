# K2 Core Runtime
K2 adds an opt-in coordination contract over existing E3/F4 memory, IDT/trap, IRQ/controller, timer, runqueue, context-switch and kernel-stack foundations. It does not duplicate the page-table engine or silently enable hardware interrupts.

## Initialization order
Memory ownership audit; GDT/TSS/IDT construction; controller admission; timer configuration; scheduler readiness; explicit preflight; running state.

## Invariants
Ranges are nonempty, page-aligned and overflow checked. W+X is rejected. Guard pages must be absent from mapped intervals. Unverified rollback poisons a transaction. Trap loading requires interrupts disabled. IRQ vectors cannot collide with CPU exception vectors. Controller selection fails closed without APIC or PIC. Tick counters saturate. Queues are bounded and reject duplicate IDs. Stacks cannot be reclaimed while current or before TLB completion.

## Integration boundary
K2 is intentionally not wired into kernel.rs; default boot remains unchanged. These tested coordination contracts do not prove hardware IDT loading, APIC programming, preemptive context switching or SMP shootdowns. Those require concrete architecture adapters and emulator/hardware evidence.
