# G5 architecture

## Design rule

D5 owns process/address-space/syscall entry and return. B3/B4 owns the active `0x40..=0x48` IPC bridge and its owner-aware cleanup. D6 owns its object/capability/handle/IPC model. G4 owns ELF validation and process-image construction. G5 is an authorization/policy layer around these existing systems, not a replacement for any of them.

## Call routing

| Number range | Owner | G5 action |
|---|---|---|
| `0..=4` | D5 | Policy preflight, then D5 `handle_syscall` unchanged |
| `5..=8` | G5 | Policy preflight, G5 registry and `KernelServices` handler |
| `0x10..=0x3f` | Reserved | Reject |
| `0x40..=0x48` | B3/B4 | Policy preflight, then existing `b3::syscall_dispatch` |
| Remaining supported range | Future extension owner | Default deny until a handler is registered and policy permits it |

The D5 register convention is retained: number in RAX, six arguments in RDI, RSI, RDX, R10, R8, R9, result in RAX. G5 does not create a second TrapFrame or a second architecture entry assembly.

## Policy and caller identity

`ProcessIdentity` is a kernel-created `(pid, generation)` token. `owner_context` obtains the current non-idle thread and resolves its process through a kernel-only trait. `ProcessPolicyTable` stores one default-deny `SyscallPolicy` per identity. Policies are mutable only before sealing. A policy record cannot be removed until the caller confirms D5 and B3/D6 teardown has completed.

## Memory boundary

`user_range` delegates address-space bounds to D5's `USER_START`, `USER_END` and `user_range_ok`. `copy_user` delegates page-permission checks and byte copies to D5 `UserMemory`. `user_string` reads only through that checked interface and stops at a caller-provided bounded output length. No G5 helper dereferences a user pointer directly.

## Authorization and IPC

`capability_owner` and `handle_access` define adapter contracts that require the current owner on every lookup. `capability_transfer` checks target validity, transfer authority and rights attenuation before the existing backend performs the transfer. `ipc_policy` takes the actual payload/transfer limits from the selected existing backend and performs a preflight; it does not create a queue or endpoint store. B3's current IPC dispatcher continues to perform its own capability and ownership checks.

## Return path

`return_validation` delegates to D5's `validate_return_frame`. `return_path` delegates final result handling and SYSRET/IRET selection to D5's `apply_outcome`. Invalid user return state is rejected by D5's established validator.

## Audit

`AuditRing<N>` is a bounded, allocation-free ring. The G5 extension dispatcher offers an audited wrapper; the runtime integration must pass the per-CPU or kernel-owned ring chosen by the kernel. Audit records contain only process identity, event kind, syscall/event code and monotonic sequence number; they do not copy user payloads.

## Deliberate non-goals for this overlay

- No ELF parser or loader.
- No address-space or page-table implementation.
- No process table or lifecycle replacement.
- No capability/handle/IPC storage implementation.
- No new SYSCALL/SYSRET assembly or GDT/TSS/IDT implementation.
- No claim that `--g5` by itself activates user-mode execution.
