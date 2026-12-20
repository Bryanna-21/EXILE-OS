# K6 Final Kernel Integration — Architecture and Acceptance

## Scope

K6 is an integration candidate, not release authorization. The `--k6` profile compiles existing K3, K4 and K5 facades together with the K6 fail-closed evidence gate. It does not activate user execution, SMP scheduling, devices, services, secure boot, or a new boot sequence.

## Single-owner map

| Concern | Authoritative owner | K6 rule |
|---|---|---|
| Physical frame inventory | H1 frame allocator | Never add a second inventory. |
| Lease lifecycle | H2 | Reuse generation/lease ownership. |
| Page mappings and W^X | E3 PageTableVm | No parallel mapper. |
| Reclamation | H3, D5 and K4 transition/shootdown guard | Do not release before required CPU acknowledgements. |
| Process identity/address space | D5/G5 | No second process table or CR3 owner. |
| Scheduling/context switching | D3/K2 and K4 adapters | No replacement scheduler. |
| IPC/capability transfer | B3/D6/G5 | Preserve syscall ABI and rights checks. |
| Device resources | I1/G2/J1-J5/K4 | Deny DMA without IOMMU or trusted-device evidence. |
| Recovery/security policy | K5 | Policy contracts are not cryptographic or durable platform backends. |

## Boot ordering target (not activated)

Validated boot information → authenticated image decision → memory/frame ownership → CPU and interrupt-controller setup → per-CPU state/AP lifecycle → address-space readiness → scheduler → process admission → capability/IPC endpoints → service startup.

K5 lacks a production cryptographic provider/trust-root provisioning path and durable monotonic storage. Authentication cannot honestly be claimed as an active first-stage boot gate. K6 preserves the current boot sequence and records this as a blocker rather than bypassing it.

## Predecessor acceptance

See K6_MANIFEST.json. K-SERVICE has an implementation-foundation candidate on unmerged PR #252. Its manifest explicitly leaves host/no_std CI and all ring-3 service, capability, IPC, restart and pc/q35 runtime evidence pending. It is not yet present on main and is not marked accepted by K6.

## Build and tests

- `python3 Nebula-Kernel/Source/EUK/scripts/audit_k6.py`
- `python3 Nebula-Kernel/Source/EUK/scripts/test_k6.py`
- `python3 Nebula-Kernel/Source/EUK/scripts/build.py --k6 --output <dir>`

QEMU pc/q35 integration, physical hardware, cryptographic boot authentication and persistent anti-rollback remain blockers. A green K6 workflow validates source-gate and compile checks; it does not certify runtime or release acceptance.
