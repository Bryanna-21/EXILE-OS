# GUARDIAN F6 — Release Notes

## Delivered

- A single F6 validation workflow for the A1-F5 regression ladder.
- A fail-closed orchestrator that runs every existing phase no_std and host-test runner.
- A scope audit that checks the F5 dependency, allowed change surface, Rust source boundaries, and opt-in kernel boundary.
- Architecture and verification records that distinguish static, compile, host, QEMU, and hardware evidence.

## Not claimed

F6 does not add a runtime threat engine, activate GUARDIAN during default boot, wire unconverted production call sites, implement a DMA/IOMMU backend, or produce QEMU/physical-hardware evidence.

## Merge gate

Do not merge this delivery until all F6 workflow checks and repository regression checks are green and the owner has reviewed the resulting evidence.
