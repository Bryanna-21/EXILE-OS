# J5 Testing and Acceptance

The J5 host harness compiles the actual ExileKernel/src/acpi module (including its MADT parser and parser tests) together with the actual J5 source. Only J4's public value types are minimally represented in the harness to isolate the J5 module from the J4 registries.

Required CI gates:
- audit_j5.py: exact changed-path allowlist, baseline ancestry, SHA-256/byte counts, protected Kernel/ and unchanged kernel source, hardware safety.
- rustfmt --check for J5 Rust.
- Python syntax checks for all J5 scripts.
- test_j5.py: J5 catalogue tests plus the actual ACPI/MADT parser tests, followed by a warnings-denied no_std compile of the actual ACPI and J5 modules.
- test_j5_integration.py: unchanged default kernel build and explicit --j5 native x86-64 kernel build, confirming the full J4/J3/J2/J1/I1/G3 feature chain.
- J1, J2, J3 and J4 regression suites.
- I1/G3 and H-series regression suites.

A green workflow on the latest PR head is the acceptance evidence. No test result is inferred from source inspection or a local package.
