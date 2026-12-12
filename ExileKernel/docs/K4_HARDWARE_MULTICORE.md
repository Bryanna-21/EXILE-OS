# K4 — Hardware integration and multicore execution

## Scope

K4 contains two dependent tracks: **K4-SMP** (multi-CPU execution) and **K4-DEV** (device and driver boundaries). This delivery establishes the integration map and an automated boundary audit. It does not claim that either track is runtime-complete.

## Existing foundations — reuse, do not duplicate

### K4-SMP

The existing `src/smp/` subsystem already owns CPU-local state, AP startup, local-APIC/IPI routing, ticket locks, preemption accounting, TLB shootdown, FPU state and per-CPU timers. The existing `.github/workflows/euk-smp-stress.yml` runs the repository QEMU regression, including its 1/2/4-vCPU matrix. K4 must extend and validate these owners rather than create a second SMP stack.

Required integration order:

1. Accept K2 memory ownership/protection and interrupt runtime.
2. Accept K2 timer-driven scheduling and context-switch lifecycle.
3. Accept K3 process/address-space activation and teardown.
4. Validate AP startup, online/offline transitions and per-CPU scheduler ownership.
5. Validate IPI delivery, ordering, timeout and CPU-offline behavior.
6. Validate remote TLB shootdown against live address-space changes.
7. Validate cross-CPU thread/process teardown and FPU state preservation.
8. Run multi-vCPU QEMU stress with race, deadlock and timeout injection.

### K4-DEV

The existing I1 resource ownership layer and J1-J4 interrupt-resource lifecycle form the device-side base. K4 must connect those contracts to K3-ABI authority and define a strict driver admission boundary.

Required integration order:

1. Require a process-bound capability for every driver resource request.
2. Bind MMIO ranges, IRQ vectors and DMA buffers to explicit owners and generations.
3. Ensure resource release is ordered against in-flight IRQ and DMA activity.
4. Require IOMMU-backed isolation for untrusted DMA-capable devices; otherwise classify the device as trusted and keep it outside the isolation claim.
5. Define driver fault containment, restart, resource revocation and stale-handle behavior.
6. Prove no device can retain access after owner teardown or generation change.

## Hard prerequisites

The K1 dependency register defines K4-SMP dependencies on K2-SCHED and K3-PROC, and K4-DEV dependencies on K2-TRAP and K3-ABI. K3-ABI itself depends on K3-PROC and K2-TRAP. Therefore neither K4 track may be activated merely because the existing modules compile.

## Evidence required for acceptance

- QEMU multi-vCPU boot with repeatable AP online/offline evidence.
- Per-CPU scheduling and interrupt-safe locking under contention.
- IPI delivery, timeout, cancellation and CPU-offline race tests.
- Remote TLB shootdown with stale-translation and teardown checks.
- Cross-CPU process/thread reclamation with no double-free or leak.
- Device admission negative tests for forged, stale and over-privileged capabilities.
- MMIO/IRQ/DMA ownership and revocation tests.
- IOMMU isolation evidence, or a documented trusted-DMA exclusion that narrows supported hardware.
- Driver crash containment and restart without kernel loss.
- Default boot regression; no implicit SMP or driver activation.

## Evidence boundary

Source audits and host tests prove source-level contracts only. A configured QEMU workflow is not a passing QEMU run. QEMU multi-vCPU results do not establish physical-hardware support. This branch intentionally changes no production source, `kernel.rs`, module graph, `Kernel/`, or default boot path.
