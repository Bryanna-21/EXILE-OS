# J4 Hardware Boundaries

J4 models controller kinds and capability declarations but does not implement a controller backend. `hardware::perform` returns `Unsupported` for every operation. No PIC/APIC/IOAPIC/MSI/MSI-X programming, MMIO, port I/O, IDT modification, interrupt enable/disable instruction, inline assembly, CR3/page-table change, DMA, bus mastering, EOI, driver startup, or physical interrupt activation is present in J4.

A committed J4 route is a committed software metadata record only. It is not a hardware route, does not imply delivery, and cannot acknowledge an interrupt. `irq::IrqTable` remains the authoritative handler table.
