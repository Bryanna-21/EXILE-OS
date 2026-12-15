# K7 Verification and Certification Inventory

## Purpose

K7 is a fail-closed evidence inventory. It checks that K2–K6 predecessor manifests exist and retain their actual acceptance state, and that each release evidence category has both an explicit `passed` status and a concrete artifact reference.

It does not run kernel tests, validate QEMU logs, verify signatures, inspect physical hardware, or authorize a release. Those actions require their respective workflows, platform backends, retained evidence, and independent review.

## Run

From the repository root:

```sh
python3 ExileKernel/scripts/audit_k7.py
python3 ExileKernel/scripts/test_k7.py
```

To make an incomplete certification inventory fail a release job:

```sh
python3 ExileKernel/scripts/audit_k7.py --require-release
```

The default audit exits successfully when the inventory is internally consistent, even if certification is blocked. This lets CI verify that blockers are correctly recorded without pretending that the kernel is release-ready. The strict flag returns non-zero while any blocker remains.

## Evidence rules

A category is accepted only when its status is exactly `passed` and it names a non-empty artifact reference. In particular:

- QEMU pc and q35 are separate categories.
- SMP QEMU is not physical-hardware acceptance.
- A source file or compile result is not runtime acceptance.
- A host-model test is not a ring-3 runtime demonstration.
- An API contract is not a production cryptographic provider or durable TPM/UEFI backend.
- A green inventory workflow is not release authorization.

The baseline is the inspected main commit `728e4b22a50b68f735fb302168a53c591e40f416`. The normal boot path, `Kernel/`, and release authorization remain unchanged/disabled.

## Current result

The inventory is expected to report K7 certification as **BLOCKED**. The K2–K6 manifests record pending runtime evidence and predecessor gaps; K5 explicitly denies release authorization. This is an honest gate result, not a kernel completion claim.
