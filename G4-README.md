# EUK G4 — ELF64 executable loading

Integration base: `euk/mission-u1-uefi-bootloader` at
`1f7b0ac7c7302c5c4fd63bda5292df8afc142d26`. The existing G4 branch was one commit behind
this base and must be fast-forwarded before applying the package.

G4 introduces bounded ELF64 parsing, x86-64 validation, immutable load planning, address-space
preflight and process-image adapters. It reuses the existing D5 address-space mapper, frame
ownership, zero-filled anonymous pages, segment population, rollback, `ProcessTable::spawn_elf`
and `prepare_launch` APIs.

Supported: static ET_EXEC, ELF64 little-endian x86-64 System V ABI, PT_LOAD and a validated
PT_TLS template. PT_INTERP and PT_DYNAMIC are rejected. Dynamic linking, relocations, and
section loading are not implemented. G4 prepares a process image and first-entry frame; it
does not claim Ring-3 execution.
