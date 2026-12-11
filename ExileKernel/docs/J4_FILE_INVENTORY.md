# J4 File Inventory

The manifest is authoritative and contains SHA-256 and byte counts for every delivered repository file except its own self-referential digest. The package contains 35 Rust source files (34 production modules and one test module), 56 named Rust tests, five Python scripts, eight J4 documents, one workflow, and the manifest.

Modified existing files: `ExileKernel/src/kernel.rs` and `ExileKernel/scripts/build.py`. No `Kernel/` paths are added or modified.
