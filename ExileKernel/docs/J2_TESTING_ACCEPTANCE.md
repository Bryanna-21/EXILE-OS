# J2 testing and acceptance

The J2 unit tests use the real J1 registry, G3 policy/vector pool, I1 identity adapter, and `IrqTable` with deterministic handlers. A test-only `IrqOperations` mock injects deterministic registration and rollback failures; it is not a hardware model. The 22 named J2 cases cover partial multi-vector rollback, rollback failure, foreign J1 registry handles, missing-owner audit detection, idempotent recovery, and a bounded `Busy` unregistration. They do not execute hardware interrupts. The dedicated workflow also runs J1/I1/G3 regressions; H1/H2/H3 audits and H2 tests; H4 ownership, failure-recovery and no_std tests; and H5 host, integration, recovery and no_std tests. Required local commands are listed in `README_FIRST.txt`.

Acceptance requires CI to run the warnings-denied no_std compile, default build, and `--j2` build on pinned Rust 1.91.1. QEMU and physical-hardware evidence are separate and are not inferred from mocks.
