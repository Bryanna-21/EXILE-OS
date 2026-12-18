# OMNI B18 — Native Service Supervision

## Scope

B18 connects the existing Batch 11 bounded supervisor policy engine to the Batch 8/7 native process runtime. PID 1 can request supervision of a bootloader-provided service module. The runtime starts the service through the B17 transactional ELF loader, tracks its real scheduler thread and PID, accepts authenticated health heartbeats, observes normal and abnormal exits, reclaims each completed child, and applies the supervisor's bounded restart budget and monotonic-tick exponential backoff.

The initial runtime configuration is deliberately static and bounded: the kernel currently exposes one configured service, `omni-service`, through the B18 acceptance syscall. The Batch 11 policy engine continues to validate bounded manifests, dependency graphs, restart policies, health deadlines and reverse-dependency shutdown policy. Dynamic manifest loading and a general multi-service userspace manager are not claimed by this integration slice.

## Syscall ABI

B18 uses previously unused native OMNI syscall numbers. It does not renumber the Batch 7 or Batch 11 ABI and does not change B17's process calls.

| Number | Name | Input registers | Result |
|---|---|---|---|
| `0x1FB` | `SYS_SERVICE_SUPERVISE` | `RDI` = user pointer to module name; `RSI` = byte length; `RDX/R10/R8/R9` = zero | `0` for clean service completion; `1` when the configured restart budget is exhausted; negative kernel status on setup/runtime error |
| `0x1FC` | `SYS_SERVICE_HEARTBEAT` | All argument registers zero | `0` for an accepted heartbeat; positive stop indication when shutdown is requested; negative status for an unregistered/stale caller |

Only PID 1 may invoke `SYS_SERVICE_SUPERVISE`. A heartbeat is attributed to the calling scheduler thread and process-table PID; callers cannot nominate another process or service identity. The selected module name is copied through PID 1's validated user address-space metadata and then checked by the existing B17 bounded module-name and Multiboot module validation.

## Runtime behavior

1. PID 1 supplies the exact module identifier `omni-service`.
2. The kernel installs a fixed-capacity `omni11::supervisor::Supervisor` manifest with a finite restart budget, health deadline and bounded exponential backoff.
3. A start action is executed by B17's real transactional ELF loader and scheduler-thread publication path. The service receives its own address-space root and monotonically allocated PID.
4. The service calls `SYS_SERVICE_HEARTBEAT`; the kernel binds that heartbeat to the current process identity.
5. The manager polls scheduler ticks and the process table. It reconciles scheduler-recorded exits, applies the B11 restart policy, and waits for the backoff deadline before respawning.
6. Every completed service child is claimed by PID 1, its IPC/capability state and user mappings are reclaimed after scheduler quiescence, and its process-table record is reaped before another instance is started.

A failed module load, scheduler publication, identity check, cleanup, or process-table transition fails closed. Restart counts and backoff are bounded; arithmetic uses saturating/checked operations from the policy layer.

## QEMU acceptance

The `native-supervision` QEMU case boots separate `omni-init` and `omni-service` ELF modules. PID 1 invokes B18 supervision. The service reports a heartbeat and then blocks without refreshing it. The real kernel enforces the health deadline, terminates the unhealthy scheduler thread, reconciles its exit record, starts three successive instances (initial start plus two permitted restarts), waits through bounded backoff, reclaims each child address space, and stops after the restart budget is exhausted. PID 1 then completes the existing service-directory, blocking IPC, cancellation and teardown scenario.

The same Batch 8 runner is used for QEMU `pc` and `q35`; hosted Rust, Zig, CMake and independent OMNI build-entry checks remain in the workflow.

## Boundaries

- No filesystem executable lookup, dynamic linking, fork/COW, signals or SMP is added.
- The B18 kernel adapter currently configures one service module statically; it does not claim dynamic manifest ingestion or general multi-service runtime topology.
- The service heartbeat is cooperative. The current single-CPU scheduler does not provide asynchronous preemption of a tight user-mode loop; health enforcement takes effect at a scheduler/syscall boundary.
- Batch 11's dependency-order and reverse-shutdown policy remains covered by its hosted state-machine tests; the B18 QEMU case proves the native spawn/heartbeat/exit/restart/reap path.
- B19 independent OMNI boot/runtime acceptance remains a separate milestone.
