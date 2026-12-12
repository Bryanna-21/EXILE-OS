# J5 Hardware Boundary

J5 is discovery-only. It performs no MMIO or port I/O, has no unsafe blocks or inline assembly, does not touch IDT state, does not activate delivery, and does not publish J4 routes. MADT GSI bases are lower-bound metadata only; redirection-entry capacity remains unknown. Firmware-derived candidates are never registered as operational J4 descriptors. A separate approved mission and independently verified evidence are required before any hardware operation can be considered.
