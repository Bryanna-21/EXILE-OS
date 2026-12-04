# G5 security model

## Principals

A process principal is a kernel-issued `ProcessIdentity` token. The identity is resolved from the currently running, non-idle thread through a kernel-only resolver. User-provided PIDs, handles and pointers are never treated as proof of ownership.

## Default-deny syscall policy

Each process receives a separate fixed-capacity `SyscallPolicy`. All calls are denied until explicitly allowed. The kernel may change policy only before sealing it. A sealed policy cannot be broadened or narrowed through the ordinary mutation API. Unknown and reserved calls remain rejected regardless of policy bits.

## Resource access

G5 does not store capabilities or handles. The caller's process identity is passed to a backend that resolves a handle in that process's own table and rechecks required rights. D6 is the adapter target for the D6 object/capability model. B3 IPC continues to use B3's existing owner-bound capability lookup and IPC service.

## Transfer

A transfer is allowed only when the source capability includes transfer authority, the target process is live/acceptable, and requested rights are a subset of source rights. The existing capability subsystem performs the actual atomic transfer and reference accounting.

## Memory

G5 performs range and length preflight, then delegates mapping and permission checks to D5 `UserMemory`. Read and write checks are distinct. No raw user pointer is converted into a kernel reference. Bounded strings require an in-range NUL terminator.

## IPC

G5 IPC preflight requires a nonzero endpoint, backend-provided payload and transfer limits, and an owner-bound send/receive authorization decision. Existing B3/D6 implementations remain responsible for queueing, delivery, blocking, cancellation, capability handoff and teardown.

## Teardown

The G5 policy record is retained until the process lifecycle and resource cleanup layers report completion. The policy table refuses early removal. Actual thread, address-space, capability, handle and IPC cleanup remains in D5/B3/D6.

## Audit

Security events are stored in a bounded ring without user payloads. Overflow increments a dropped-record counter rather than allocating or blocking.

## Trust boundary and known gaps

These primitives do not by themselves activate the CPU privilege boundary. Production isolation still requires the kernel's actual syscall call site to perform G5 policy preflight for every syscall, correct per-CPU syscall state, consistent GS swapping on user-originated traps, a valid TSS RSP0 on every relevant CPU, and a controlled user-mode runtime test. The overlay explicitly does not claim these hardware/runtime conditions are met.
