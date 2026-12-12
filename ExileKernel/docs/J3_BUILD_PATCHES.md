
# J3 integration patch contract

The application helper applies three narrowly scoped changes against the verified main baseline:

1. `ExileKernel/src/kernel.rs`: add a `#[cfg(euk_j3)] mod j3;` declaration immediately after the existing opt-in J2 module declaration. No call site is added.
2. `ExileKernel/scripts/build.py`: add `--j3`; make it imply `--j2`; add `--cfg euk_j3` only when explicitly selected.
3. `ExileKernel/src/j2/handle.rs`: add a read-only `registry_tag()` accessor to the existing non-clonable J2 binding capability.

The helper verifies the exact baseline Git blob SHA for all three files and refuses if the expected patch context is absent or ambiguous. It records the resulting modified-file SHA-256 values in `J3_MANIFEST.json` after application. No predecessor behavior, default feature selection, IRQ dispatch implementation, or protected `Kernel/` file is changed.
