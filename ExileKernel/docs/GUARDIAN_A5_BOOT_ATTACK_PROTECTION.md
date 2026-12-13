# GUARDIAN A5 — Boot Attack Protection

## Purpose

A5 defines a bounded, fail-closed decision contract for boot-chain integrity. It covers authenticated firmware/boot baselines, boot-configuration integrity, rollback-floor status, early-loaded component authorization, measured component digests, and an explicitly authorized restricted-recovery path.

## Implementation

`src/guardian_a5/mod.rs` provides:

- A fixed-capacity inventory of at most eight early boot components.
- Per-component authorization and measurement requirements.
- Expected-versus-measured 32-byte digest equality checks; all-zero digests are rejected.
- Duplicate component-kind rejection.
- Explicit prerequisites for A1 verification, A3 authorization, and A4 activation.
- Firmware baseline, authenticated configuration, and rollback-floor gates.
- Strict separation between normal boot and restricted recovery.
- No allocation, unsafe code, external crate, or default boot-path activation.

## Decision semantics

Normal boot is permitted only when every A1–A4, firmware, configuration, rollback, and component condition is satisfied. Any missing or inconsistent evidence denies normal boot.

Recovery is never an automatic fallback. It is permitted only when explicitly requested through an authenticated control path, the recovery image is authorized and present as a measured/authorized component, firmware baseline/configuration/rollback evidence is valid, and the bounded component inventory validates. The result is `PermitRestrictedRecovery`, not normal boot.

## Trust boundary and limitations

A5 is a policy evaluator, not a firmware measurement implementation. Its `BootEvidence` is a caller-supplied snapshot. Production adapters must populate it only from authenticated A1–A4 records and platform verifiers; arbitrary caller-created booleans are not cryptographic proof.

This change does **not** implement firmware/UEFI variable access, TPM measurements, secure-element storage, durable anti-rollback storage, flash write protection, bootloader patch detection, signed configuration parsing, recovery media loading, or hardware isolation. It does not prove persistence detection against a hostile firmware. Those require platform-specific backends and separate runtime evidence.

A1's production signature verifier remains fail-closed for unsupported algorithms. A3 authorization remains dependent on A1. A4 remains a dormant coordinator. A5 therefore remains dormant and does not claim Secure Boot or end-to-end boot attack prevention.

## Validation

Run:

```sh
python3 ExileKernel/scripts/audit_guardian_a5.py
python3 ExileKernel/scripts/test_guardian_a5.py
```

The test runner compiles a standalone `no_std` library and executes host tests using the repository's pinned Rust toolchain. These checks establish policy behavior only; they are not QEMU, firmware, TPM, or physical-hardware evidence.
