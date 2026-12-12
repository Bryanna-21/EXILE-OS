# H5 file inventory

The package contains:
- 13 H5 Rust modules including embedded tests (12 production modules + tests).
- 6 Python application, audit and test scripts plus 1 PowerShell integration helper.
- 9 H5 design, API, policy, lifecycle, integration, failure, acceptance and delivery documents.
- 1 new GitHub Actions workflow.
- 1 implementation manifest.
- 1 README_FIRST and 1 checksum manifest at package root.

The two existing integration targets are modified only when `apply_h5.py` is run:
`ExileKernel/src/kernel.rs` and `ExileKernel/scripts/build.py`.
No protected H1/H2/H3/H4 implementation or `Kernel/` path is modified.
