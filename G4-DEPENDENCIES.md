# G4 dependency map

G4 adds strict ELF64 parsing, validation, load planning, preflight checks,
process-image orchestration and first-entry preparation. It reuses existing
D5 memory and process primitives rather than duplicating them.

## Reused D5 foundations

- `address_space.rs`: physical-frame allocation, page tables, user mappings,
  permissions, NX handling, address-space ownership and destruction.
- `elf.rs`: low-level segment mapping, file population, BSS zeroing, stack
  setup and its existing failure rollback.
- `process.rs`: `ProcessTable::create`, process limits and ownership transfer.
- `usermode.rs` / `prepare_launch`: existing first-entry preparation
  primitives. These do not establish that ring-3 execution is safe.

## G4 execution path

1. `integration::create_process_image` calls `process_image::spawn`.
2. `process_image::spawn` builds a G4 load plan and checks the planned page
   count against process limits.
3. It creates a D5 `AddressSpace` using the supplied kernel PML4.
4. `loader::load` performs G4 mapping preflight and validates all segment
   population ranges before delegating actual mapping and population to
   `crate::elf::load`.
5. The G4 loader checks the resulting image against its validated plan and
   attempts reverse-order rollback if the upstream result is inconsistent.
6. `process_image::spawn` checks the actual mapped-page count and registers
   the address space using `ProcessTable::create`.
7. If loading or registration fails, it attempts to destroy the still-owned
   address space and reports cleanup failure rather than silently claiming
   successful cleanup.

G4 deliberately does not use `ProcessTable::spawn_elf` as a shortcut:
that API would bypass the G4 loader's preflight and validation path.

## Runtime boundary

G4 does not activate the new address space, load CR3, or claim that a
ring-3 process has executed. The existing usermode/exception path documents
that SWAPGS handling is still required for safe ring-3 entry and exit.
A valid high-half kernel mapping and the necessary trap/entry integration
must also be established before address-space activation can be considered
safe.

Host tests, static audits, no_std compilation, pinned-target builds, QEMU
execution and physical-hardware validation are separate evidence categories.
Passing this dependency audit alone proves none of those runtime properties.
