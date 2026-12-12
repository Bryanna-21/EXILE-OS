# J5 — Firmware Interrupt-Topology Discovery and Reconciliation

## Status

J5 is a proposed continuation, not a pre-existing approved milestone. It consumes the repository's existing ACPI MADT parser and J4 abstractions. It does not replace either subsystem.

## Data model

A bounded immutable catalogue records the local APIC firmware address/flags, processor UID and APIC ID facts, IOAPIC firmware IDs/addresses/GSI bases, ISA source overrides, NMI entries, and the count of unsupported MADT entries. Capacities match the existing parser: 64 CPUs, 8 IOAPICs, 16 ISA overrides and 16 local-APIC NMI entries.

Construction rejects malformed public count fields before slicing, zero or unaligned local-APIC addresses, duplicate processor UIDs/APIC IDs, duplicate IOAPIC IDs/addresses/GSI bases, invalid ISA source numbers, duplicate/conflicting NMI assignments, unknown NMI processor UIDs and invalid LINT values. Structural ACPI errors (checksum, truncation, entry lengths and parser capacities) remain the MADT parser's responsibility.

## Identity and reconciliation

Every stored fact has a deterministic domain-separated FNV-1a identity qualified by a nonzero caller-supplied catalogue generation. A reference from another generation is stale. Hashes are identifiers only; they are not authentication tokens, ownership capabilities or hardware identities.

ISA source candidates cover the 16 ISA IRQs. Explicit firmware overrides are normalized; absent overrides resolve to the ISA defaults (identity GSI, active-high, edge). IOAPIC selection is only a firmware candidate based on the highest advertised GSI base not above the requested GSI. Since MADT does not encode redirection-entry capacity, J5 never claims that the selected IOAPIC actually covers that GSI.

## J4 boundary

J5 creates descriptive J4-compatible candidate records, not operational ControllerDescriptor or SourceDescriptor registrations. Firmware metadata cannot supply J4 verified capabilities, controller ownership, or an operational route. Every candidate explicitly requires independent hardware evidence. No J4 registry is mutated.

## Hardware exclusions

No PIC/APIC/IOAPIC programming, MSI/MSI-X activation, MMIO, port I/O, inline assembly, IDT activation, interrupt-delivery activation, route publication, or default boot-path change is included. The J5 module is compiled only under euk_j5, nested in J4; --j5 implies --j4 and predecessor features. The default kernel source/module graph remains unchanged.

## Future proposals only

Potential future work requiring separate project-owner approval and explicit specifications: independent IOAPIC redirection-capacity evidence; safe controller capability discovery; concrete controller backends; MSI/MSI-X resource integration; APIC timer/IPI and SMP routing. These are not J6+ commitments and are not implemented here.
