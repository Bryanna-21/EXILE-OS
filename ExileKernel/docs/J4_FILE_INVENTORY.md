# J4 File Inventory

The manifest is authoritative and contains SHA-256 and byte counts for every delivered repository file except its own self-referential digest. The package contains 35 Rust source files (34 production modules and one test module), 56 named Rust tests, five Python scripts, eight J4 documents, one workflow, and the manifest.

Modified existing files: `ExileKernel/src/kernel.rs`, `ExileKernel/scripts/build.py`, `ExileKernel/scripts/test_i1_integration.py`, and `ExileKernel/I1_MANIFEST.json`, `ExileKernel/scripts/audit_j2.py`, `ExileKernel/J2_MANIFEST.json`, `ExileKernel/scripts/audit_j3.py`, `ExileKernel/J3_MANIFEST.json`, and `ExileKernel/scripts/audit_j1.py`. The predecessor audit changes only authorize the enumerated J4 paths and verify successor hashes; no hardware behavior is enabled and no `Kernel/` paths are added or modified.
