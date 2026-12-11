# J5 File Inventory

The authoritative file list, SHA-256 digests and byte counts are recorded in ExileKernel/J5_MANIFEST.json. The manifest excludes its own self-referential digest and the audit script's self-digest. The J5 implementation remains a single cohesive bounded catalogue module; test harnesses compile the actual ACPI/MADT parser rather than reimplementing its behavior.

Modified integration files are limited to ExileKernel/scripts/build.py, ExileKernel/src/j4/mod.rs, the J1/J2/J3 predecessor audit allowlists, the J4 audit's exact J5 successor-path allowance, and the J4 successor manifest's build-script and J4 module integrity records. ExileKernel/src/kernel.rs and all paths under Kernel/ remain unchanged.
