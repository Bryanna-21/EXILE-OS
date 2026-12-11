# J5 — Firmware Interrupt-Topology Discovery and Reconciliation

## Status and scope

J5 is a proposed architectural continuation of merged J1–J4, not a previously approved specification. It adds a read-only normalization layer over the existing validated ACPI MADT parser. It does not replace that parser or activate interrupt hardware.

## Source-of-truth boundary

The MADT parser already validates SDT checksum and table bounds, checks known entry sizes, rejects duplicate APIC IDs and duplicate IOAPIC IDs/addresses, validates LAPIC/IOAPIC addresses, decodes ISA polarity/trigger fields, and bounds CPU/IOAPIC/override/NMI arrays. J5 consumes those parsed values and adds a generation-qualified catalogue, duplicate processor-UID checks, duplicate GSI-base detection, NMI processor-reference checks, stable firmware identities, and explicit J4 candidate descriptions.

J5 records firmware facts, not operational claims. CPU flags, IOAPIC address/GSI base, overrides, and NMI records remain firmware declarations. MADT does not encode IOAPIC redirection-entry count, so GSI upper bounds remain unknown. J4 candidates have no verified capability mask and require independent hardware evidence before admission.

## Safety invariants

No PIC/APIC/IOAPIC programming, MSI activation, MMIO, port I/O, inline assembly, IDT activation, interrupt delivery, or route activation is introduced. J5 does not mutate J4 registries. The future build option is opt-in and must imply the existing J4 build chain. The default boot path is unchanged.

## Identity and lifetime

Each fact receives a deterministic FNV-1a identity derived from its domain and firmware identifiers. A caller-supplied nonzero catalogue generation qualifies references; references from another generation are rejected. Identity hashes are identifiers, not authentication or hardware ownership tokens.

## Capacity and errors

The catalogue uses fixed arrays matching parser maxima: 64 processors, 8 IOAPICs, 16 ISA overrides, and 16 NMIs. Capacity errors are explicit. Validation stops at the first deterministic error in MADT order. The parser remains responsible for structural, truncation, and checksum errors.

## Limitations

The parser does not expose every ACPI interrupt-controller entry type, including x2APIC NMI and other platform controller types; J5 preserves the unsupported-entry count rather than interpreting them. Firmware GSI intervals cannot be proven without independently measured redirection-entry capacities. No hardware backend or verified-capability provider is included.

## Future proposals (not approved milestones)

Potential follow-on work, requiring project-owner approval and separate specifications: read-only hardware capability probing with strict safe-access policy; independently evidenced IOAPIC redirection capacity; hardware controller backends; MSI/MSI-X resource integration; APIC timer/IPI and SMP routing integration. None is implemented or implied by J5.
