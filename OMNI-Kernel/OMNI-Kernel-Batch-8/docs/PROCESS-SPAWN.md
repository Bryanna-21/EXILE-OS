# OMNI B17 — Native User-Space Process Creation

## Scope

B17 extends the merged B16 process registry and persistent PID 1 runtime with a first native user-space child-process creation path. It loads only static ELF64 executables that were supplied as named Multiboot modules by the bootloader. It does not add filesystem executable lookup, dynamic linking, `fork`/COW, signals, SMP, or service supervision.

## Syscall ABI

The B17 calls are native OMNI extensions. They do not renumber the B7 or B11 syscall tables.

| Number | Name | Input registers | Result |
|---|---|---|---|
| `0x1F9` | `SYS_PROCESS_SPAWN` | `RDI` = user pointer to module name; `RSI` = byte length; `RDX/R10/R8/R9` must be zero | Positive child PID on success; negative status on failure |
| `0x1FA` | `SYS_PROCESS_WAIT` | `RDI` = direct child PID; `RSI` = writable user pointer to an `i64` status output; `RDX/R10/R8/R9` must be zero | Zero on success (status written to user memory); negative status for wait errors |

The module name is a length-delimited byte string of 1–64 ASCII characters. Allowed characters are letters, digits, hyphen, underscore, and period. Paths, whitespace, NUL bytes, and dot-only names are rejected. The kernel copies the name through the caller's address-space metadata and verifies the user mapping before looking it up.

## Executable trust and loading

A spawn request selects an exact, unique Multiboot module name. The bootloader-provided module list is the executable allowlist for this milestone. No user-controlled physical address or arbitrary kernel pointer is accepted.

The selected module must pass the existing ELF64 parser and transactional process loader. The loader validates the image against the fixed user window, maps PT_LOAD pages with non-writable executable permissions where appropriate, zeroes BSS, creates the bounded user stack, and publishes the address-space root before scheduler publication. A failed load or scheduler publication rolls back the unpublished process reservation and address-space resources.

Each process receives a distinct page-table root and address-space metadata. The parent and child may use the same virtual addresses without sharing their page tables or user frames.

## Parent and child lifecycle

The process table assigns monotonically increasing PIDs and records the direct parent, address-space ID, scheduler thread identity, entry point, stack pointer, lifecycle state, exit status, wait-claim state, and reclamation state.

A parent may wait only for a direct child. A child's exit result may be claimed once. The wait syscall writes the signed exit status through the caller's validated user pointer and returns zero on success, keeping negative child exit values distinct from kernel errors. Normal `SYS_EXIT` status is recorded at the syscall boundary. If a child exits through a fault or scheduler kill, the wait path reconciles its status from the scheduler's bounded exit log using the recorded generation-tagged thread identity.

The runtime retains child address-space roots until scheduler execution is quiescent. Teardown then removes process-owned IPC state and user metadata, unregisters the root, frees allocator-owned user leaf frames and page tables, and reaps children before parents. The recursive user-space teardown API must only be used when every USER leaf was allocated by that mapper's frame source; supervisor/kernel leaf mappings are preserved.

## QEMU acceptance scenario

The `native-spawn` QEMU case boots a Multiboot image containing separately named `omni-init` and `omni-child` ELF modules. Ring-3 PID 1:

1. Calls `SYS_PROCESS_SPAWN` for `omni-child`.
2. Receives child PID 2 in a separate address space.
3. Calls `SYS_PROCESS_WAIT` for that direct child.
4. Observes the child's distinctive exit status 7.
5. Continues the existing service registration, blocking IPC receive, cancellation, and PID 1 cleanup scenario.

The separate `native-init` case retains the B16 single-module persistent-init regression. Both cases run under the real QEMU `pc` suite; the workflow also runs the configured `q35` suite.

## Explicit limitations

- Executables must be preloaded as Multiboot modules; there is no VFS path lookup.
- Only the existing static ELF64 load model is supported; no interpreter, dynamic linker, relocation processing, or shared libraries are added.
- Process creation is bounded by the process table, address-space registry, scheduler slots, and page-sink capacity.
- Child resources are reclaimed after scheduler quiescence, not immediately at the instant a child exits.
- B18 adds a bounded native service-supervision runtime on top of this spawn/wait path; see `SERVICE-SUPERVISION.md`. This does not establish B19 independent-system acceptance.
