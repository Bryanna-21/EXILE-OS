# J4 Build Patches

Nine existing files are modified, using exact baseline blob checks in `apply_j4.py`:

1. `ExileKernel/src/kernel.rs`: declares `mod j4` only under `#[cfg(euk_j4)]`.
2. `ExileKernel/scripts/build.py`: adds `--j4`, makes it imply `--j3`, and emits `--cfg euk_j4` only for the explicit flag.
3. `ExileKernel/scripts/test_i1_integration.py`: adjusts the expected source-line metadata offset for J4's dormant cfg-gated module.
4. `ExileKernel/I1_MANIFEST.json`: refreshes the I1 integration-test digest; the I1 runtime implementation and boot path are unchanged.
5. `ExileKernel/scripts/audit_j2.py` and `ExileKernel/J2_MANIFEST.json`: admit only the enumerated J4 paths and refresh the audit digest.
6. `ExileKernel/scripts/audit_j3.py` and `ExileKernel/J3_MANIFEST.json`: admit the J4 successor paths and verify shared-file hashes against the J4 manifest.
7. `ExileKernel/scripts/audit_j1.py`: admits only the enumerated J4 paths while preserving J1's existing SystemLog repair check.

The dependency chain is `--j4` → `--j3` → `--j2` → `--j1` → `--i1` → `--g3`. No J4 call is added to the boot path. The default build remains unchanged.
