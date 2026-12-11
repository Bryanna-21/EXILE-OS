# J1 File Inventory

Production Rust: 19 modules under `src/j1/` (`mod.rs` plus 18 implementation modules).
Rust tests: `src/j1/tests.rs`.

Scripts: `audit_j1.py`, `apply_j1.py`, `j1_common.py`, `test_j1.py`,
`test_j1_integration.py`. The harness reuses the merged I1 host harness and compiles
the production G3 interrupt-vector pool.

Documentation: J1 baseline, architecture, API, integration, build validation,
testing acceptance, failure recovery, file inventory and implementation report.

CI: `.github/workflows/euk-j1.yml`. J1 changes are limited to its own module,
scripts, docs, manifest/workflow, and the two intended integration files
(`src/kernel.rs`, `scripts/build.py`, `scripts/test_i1_integration.py`, and `I1_MANIFEST.json`). No `Kernel/` files, dependency manifests,
or generated binaries are included.
