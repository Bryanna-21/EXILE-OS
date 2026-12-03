# UEFI Test Matrix — Mission U1 (G3-rebased source)

## Current fixed-source verification

These checks were executed against the corrected source files in this delivery package:

| Check | Result |
|---|---|
| Python syntax (`test_u1.py`, `uefi_image.py`, `uefi_test.py`) | pass |
| C loader compile (`gcc -Wall -Wextra -Werror -fanalyzer`) | pass |
| C loader tests | 1,335 checks, 0 failed |
| Six PE32+ loader variants (`release`, `test-exit`, `stale-key`, `alloc-collision`, `bad-map`, `bad-bootinfo`) | all compiled |
| Existing packaged UEFI ELF accepted by corrected C validator | pass; 3 load segments, entry `0x100192` |
| Installer Python syntax and transformation fixtures | pass |

The packaged ELF is a historical artifact from the original U1 base commit. It proves the revised parser still accepts that image; it is **not** a fresh G3 kernel build.

## Historical U1 baseline evidence

The original U1 delivery report records the following results at base commit `ebbda380c97cb7c8159a51f93e805cf532f9ce9b`. They are retained as historical evidence and have **not** been rerun against the G3-rebased source:

| Test | Historical result |
|---|---|
| C loader tests with ASan/UBSan | 1,317 checks, 0 failed |
| Rust `uefi_boot` unit tests | 7 passed |
| C-built BootInfo blobs vs Rust validators | 22 cases, identical verdicts |
| PE32+ loader variants | 6 compiled |
| OVMF matrix | 16/16 passed |
| Demo UEFI image | reached `EUK BOOT_OK` |

The historical OVMF matrix covered q35/pc/no-GOP boots, stale memory-map key retry, malformed ELF inputs, missing kernel, invalid memory-map descriptor size, allocation failure, corrupt BootInfo rejection, and release-loader error return.

## G3 integration changes

The installer applies U1 to a new branch based on the pushed G3 branch. It:

- preserves G2/G3 build flags and Windows compiler selection;
- preserves G3 PCI discovery and F3 VM self-test in the extracted common boot tail;
- runs U1 host checks before the concurrency-heavy C5 host tests;
- runs the required OVMF matrix before the separately gated F3 boot cases;
- fails if OVMF is missing rather than silently skipping the UEFI matrix.

## Not yet verified in this environment

The current execution environment did not provide Rust, QEMU, OVMF firmware, or mtools, and GitHub cloning failed because DNS resolution was unavailable. Therefore these checks remain required on the integrated G3 branch:

1. Rust 1.91.1 `x86_64-unknown-none` build using `scripts/build.py --uefi`.
2. Rust `uefi_boot` tests and C/Rust BootInfo cross-check.
3. Fresh UEFI ELF validation against the newly built kernel.
4. QEMU + OVMF matrix, with `EUK_REQUIRE_OVMF=1`.
5. Multiboot regression and the existing G3 regression suite.

No physical-hardware or Secure Boot support is claimed.
