# J4 Build Patches

Two existing files are modified, using exact baseline blob checks in `apply_j4.py`:

1. `ExileKernel/src/kernel.rs`: declares `mod j4` only under `#[cfg(euk_j4)]`.
2. `ExileKernel/scripts/build.py`: adds `--j4`, makes it imply `--j3`, and emits `--cfg euk_j4` only for the explicit flag.

The dependency chain is `--j4` → `--j3` → `--j2` → `--j1` → `--i1` → `--g3`. No J4 call is added to the boot path. The default build remains unchanged.
