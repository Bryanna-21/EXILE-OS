# H3 repository integration

The `apply_h3.py` patcher updates four existing repository files using exact anchors:
`ExileKernel/src/kernel.rs`, `ExileKernel/scripts/test_f4.py`,
`ExileKernel/scripts/test.py`, and `.github/workflows/euk-u2.yml`.

The test harnesses previously declared `frame_alloc`, `virt_addr`, `page_perms`, E3 and
E4 but omitted H2. E3's `h2_provider.rs` imports `crate::h2`, so the generated host crate
could not compile. The patcher inserts H2 after `frame_alloc` in both module lists.

The workflow is extended to run H3 static audit, patcher regression tests, host tests and
warnings-denied `no_std` compilation. The H3 delivery branch and `main` are added to the
push branch filter.

All four files are patched in one guarded operation. Missing or duplicate anchors abort
before writes; rerunning after success is a no-op. The only kernel change is a dormant
`mod h3;` declaration with `#[allow(dead_code)]`. There is no boot-time H3 call.
