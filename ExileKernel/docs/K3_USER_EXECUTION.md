# K3 — User execution, process lifecycle and protected ABI

## Purpose

K3 integrates the existing D5, G4, B4, D6 and G5 implementations into one verifiable user-execution dependency chain. It does not create parallel process, ELF, address-space, syscall, capability or IPC implementations.

The integration repair also adjusts the B4 integration runner for K3 validation and extends the inherited J1/J2/J3/J4 successor-audit allowlists so the K3 delivery and its compile-time module change are recognized without weakening protected-path checks. It binds D5/G4/G5/B4 build configurations to the existing page-table-backed `d5/address_space.rs` module. The high-half-only build retains its separate bounded mapping metadata module. This is a compile-time module-path correction only; it does not activate address-space switching or alter the default boot path.

The current K3 delivery is the **integration-validation foundation**. It proves the existing host-model and no_std integration suites still compose. It is not a claim that a ring-3 process has booted on QEMU or physical hardware.

## Existing implementation reused

| Layer | Existing owner | Contract exercised |
| --- | --- | --- |
| Process address spaces | D5 `d5/address_space.rs` | User/supervisor separation, W^X, ownership, rollback, activation constraints |
| Process lifecycle | D5 `d5/process.rs` | Process-owned address space, thread ownership, exit, zombie, collect/reclaim |
| ELF image | D5 `d5/elf.rs` and G4 `g4/` | Checked ELF64 parsing, PT_LOAD permissions, BSS, stack and atomic rollback |
| First user context | D5 `d5/usermode.rs`, G4 `g4/entry.rs` | Validated iret frame and launch preparation |
| Syscall/IPC bridge | B4 `b3/` | D5 syscall preservation, IPC dispatch, block/resume and process/thread cleanup |
| Capability and IPC objects | D6 `d6/` | Generation-checked handles, rights attenuation, atomic transfer, revocation and teardown |
| Syscall policy | G5 `g5/` | Default-deny policy, trusted caller identity, bounded copy, route and return validation |

## Required lifecycle

```text
Create process
  -> create isolated address space
  -> validate and load ELF image
  -> create process-owned thread
  -> prepare and validate first ring-3 frame
  -> activate process address space and enter ring 3
  -> route validated syscall / capability / IPC operation
  -> handle block, wake, fault or exit
  -> terminate threads and IPC state
  -> deactivate address space
  -> reclaim mappings and process resources
  -> collect zombie status
```

The existing host-side code covers substantial portions of this chain. The actual hardware activation sequence is still gated on K2.

## Hard prerequisites before runtime activation

K3 must not enable user execution until all of these have independently passed:

1. **K2-MEM:** authoritative H1/H2/H3 ownership with live U2/U3 page-table mapping, rollback, TLB invalidation and reclamation.
2. **K2-TRAP:** ordered GDT/TSS/IDT setup, safe user-origin exception entry, mapped interrupt controllers and validated interrupt/exception return.
3. **K2-SCHED:** timer-driven scheduling, context-switch ownership, kernel-stack/TSS RSP0 handoff, preemption and safe thread teardown.

A host test or a prepared `TrapFrame` is not proof of a real privilege transition. D5 explicitly documents that address-space activation is unsafe until the kernel is mapped in the upper half. G4's `prepare_launch` prepares a frame; it does not schedule, switch CR3 or execute ring 3.

## Acceptance evidence for full K3

- A QEMU boot launches a real static x86-64 ELF process in ring 3.
- User and kernel address spaces are isolated; W^X and unmapped guards are verified from live page tables.
- A real user syscall enters the kernel, validates arguments and returns through the approved frame path.
- Capability rights, revocation, IPC transfer, block/wake and process teardown are exercised from real user callers.
- User faults terminate only the offending process; the kernel remains alive.
- Process exit, zombie collection and all address-space/IPC/thread resources are reclaimed without leaks.
- The default boot path remains unchanged unless a separately approved K3 runtime flag is selected.

## Evidence delivered by this integration-validation foundation

`scripts/audit_k3.py` verifies source ownership and activation boundaries. `scripts/test_k3.py` runs the existing G4, B4 and G5 suites and their no_std metadata checks. These are host/compiler evidence only. They do not claim QEMU ring-3 execution, live CR3 switching, or physical-hardware validation.

## Non-goals

- No second process table, ELF loader, address-space implementation, syscall ABI, capability system or IPC implementation.
- No default boot activation.
- No SMP or remote TLB-shootdown claim.
- No dynamic linker, PT_INTERP, or arbitrary userland ABI promise.
- No claim that host tests prove hardware privilege isolation.
