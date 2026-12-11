# I1 Validation

Each check is recorded separately. Environment: rustc 1.97.0 (the repository pins 1.91.1; `EUK_ALLOW_UNPINNED_RUSTC=1`), Linux x86-64, installed Rust target `x86_64-unknown-linux-gnu` only. No QEMU, GRUB, xorriso or `x86_64-unknown-none` target is installed, and package installs are disabled. Kernel builds therefore use `EUK_TARGET=host`.

| # | Check | Command | Result |
|---|---|---|---|
| 1 | I1 static audit (inventory, forbidden constructs, wiring, manifest, protected files vs base) | `scripts/audit_i1.py` | PASS |
| 2 | I1 host tests (36 I1 tests; 71 incl. G1/e2 tests compiled into the harness) with `-D warnings` | `scripts/test_i1.py` | PASS |
| 3 | `#![no_std]` compile of production G1/G2/G3/I1 with `-D warnings` | `scripts/test_i1.py` | PASS |
| 4 | apply script tests | `scripts/test_apply_i1.py` | PASS |
| 5 | I1 integration (harness uses production sources; G1 cross-check; G1+G2 adapter; G3 policy; dormancy; default and `--i1` builds; no I1 warnings; default `.text`/`.data` identical to base, `.rodata` identical modulo the 4 shifted source lines) | `scripts/test_i1_integration.py` | PASS (11/11) |
| 6 | G-series regressions: `test_pci`, `test_g2`, `test_g3`, `test_g4`, `test_g5`, `audit_g3`, `audit_g4`, `audit_g5` | each script | PASS |
| 7 | H-series: `test_h2`, `audit_h1`, `audit_h2`, `audit_h3`, `test_apply_h2`, `test_apply_h3` | each script | PASS |
| 8 | `test_h3.py` | | FAIL, **identical on the untouched base commit** (rustc 1.97 `dead_code` in the h3 no_std check: "methods `staged_copy` and `set_handoff_inventory` are never used"). Not caused by I1; expected to pass on pinned 1.91.1 but not verified here. |
| 9 | F-series: `test_f4`, `test_f5` | each script | PASS |
| 10 | U-series: `test_u2`, `test_u3`, `test_u4`, `audit_u3`, `audit_u4` | each script | FAIL, **identical on the untouched base commit** (`test_u*`: "`#![no_std]` attribute can only be used at the crate root" under rustc 1.97; `audit_u3/u4`: history/baseline comparisons already fail on base). `test_apply_u4` PASS. Not caused by I1; not verified on the pinned toolchain. |
| 11 | `git diff --check` | | see delivery report (run before commit) |
| 12 | Default kernel build (host target) incl. Multiboot header check performed by `build.py` | `build.py` | PASS (host target) |
| 13 | Explicit I1 build (host target) | `build.py --i1` | PASS; no warnings originate in `src/i1/` |
| 14 | Bare-metal `x86_64-unknown-none` build | | NOT RUN (target not installed) |
| 15 | Full Multiboot ELF/ISO verification | | NOT RUN (no GRUB/xorriso) |
| 16 | QEMU boot | | NOT RUN (no QEMU) |
| 17 | GitHub Actions run of `euk-i1.yml` | | NOT RUN locally; the workflow YAML parses; remote result is reported separately after the push |

A "PASS" on host-target builds means compile and link of the host-target kernel image only; it is not evidence of boot behavior.

## What the I1 tests cover

Valid and invalid descriptors; range overflow; alignment failures; zero length; 32-bit, 64-bit and I/O BAR decoding; malformed BAR metadata and reserved types; slot conflicts and overlapping BARs; overlapping, non-overlapping, duplicate and shared reservations; stale and foreign handles; generation exhaustion and slot retirement; table exhaustion and device quota; ownership mismatch; unauthorized, repeated and partially failing release; recovery of pending releases; audit detection of corruption (overlap, duplicate, generation, live-count and owner-index drift, RAM overlap) and bounded findings; G3 policy preservation; the G1 cross-check and G1+G2 transactional adapter with rollback; dormancy.


## Rebase status (2026-12-11)

This delivery targets GitHub `main` at `0eed7708552eb8480307786c9cf6715e2ab8177f`. The PASS results above were recorded on the original I1 base and are not claimed as fresh results against this newer base. Re-run the complete `euk-i1.yml` workflow on the delivery branch before merging. The packaging environment did not have an executable Rust compiler, so Rust compilation and kernel tests were not re-run during this rebase.
