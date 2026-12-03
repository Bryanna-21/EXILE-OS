# G4 evidence

Fresh package review:
- ZIP integrity check passed (`testzip` returned no corrupt member).
- All 31 entries listed in `G4-SHA256SUMS.txt` matched their SHA-256 values before this review's corrections; the manifest is regenerated for the corrected archive.
- Python syntax checks are run for the installer and all three scripts.
- ELF permission policy corrected: ELF segments with PF_R unset are still mapped readably, as x86-64 page permissions do not provide an ordinary read-disable bit. Regression tests cover PF_X-only and PF_W-only inputs.

Not run in this environment:
- Rust host tests, no_std compilation, pinned Rust 1.91.1 bare-metal build, linker validation, QEMU, or physical hardware. No Rust compiler or QEMU binary is available here.
- The repository-dependent integration audit requires applying the package to the U1 repository checkout first.
- No Ring-3 process launch is claimed; exception-entry SWAPGS and a boot-wired user ELF fixture remain outside this package's validated scope.

Do not treat package integrity or Python checks as Rust/build/runtime validation.
