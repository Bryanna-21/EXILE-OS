# G2 Validation Report

## Baseline

- Target branch: `euk/mission-g2-pci-resources`.
- Required base: F3 commit `0f0be5e85b44b282ce8c539652666809c29b1176`.
- Preserved G1 ancestor: `80a6929b735d73f8e3b95f01b9536c8a4a3079dc`.
- The overlay installer checks that HEAD is exactly the F3 base before modifying files.

## Checks performed in the packaging environment

| Check | Result | Evidence |
|---|---|---|
| Python syntax for added scripts | PASS | `py_compile` completed for both delivered Python scripts |
| Installer anchor compatibility | PASS | All five exact anchors reviewed against F3 branch files; installer applied twice to a disposable anchor fixture and remained idempotent |
| Source whitespace check | PASS | All delivered text files checked for trailing whitespace |
| MMIO rollback/unmap state tracking | Added tests; not executed | Rust compiler unavailable in packaging environment |
| Full DMA allocation constraint validation | Added test; not executed | Rust compiler unavailable in packaging environment |
| Rust host tests | Not run here | `rustc` is not installed in the packaging environment |
| G1 regression suite | Not run | Requires Rust compiler |
| G2 host suite | Not run | Requires Rust compiler |
| no_std metadata compilation | Not run | Requires Rust compiler 1.91.1 |
| Pinned kernel build | Not run | Requires Rust 1.91.1, `x86_64-unknown-none` sysroot, GCC and linker |
| QEMU execution | Not run | QEMU binary is not available in this environment |
| Physical PCI/DMA validation | Not run | No physical test hardware available |
| Git diff --check | Not run | The packaging workspace is an overlay, not a full Git checkout |
| ZIP integrity | PASS | Final archive tested with `zipfile.testzip()`; exactly 20 entries verified |
| SHA-256 | PASS | Companion `.sha256` sidecar generated from the final archive |

## Commands to run after applying the overlay

```sh
python3 ExileKernel/scripts/apply_g2_overlay.py .
python3 ExileKernel/scripts/test.py
python3 ExileKernel/scripts/build.py --g2 --test-exit --output build/g2-pci-resources
```

Use the project's pinned Rust 1.91.1 toolchain and `x86_64-unknown-none` target. Do not set `EUK_TARGET=host` as a substitute for the freestanding kernel build.

## Windows/Git Bash integration correction

The first user-side run exposed an MSYS path conversion defect: Python emitted `/c/...` paths into Rust `#[path]` attributes, which Windows rustc interpreted as `C:\c\...`. The corrected `test_g2.py` now converts source paths using `cygpath -m`. The installer also updates `build.py` to select the pinned Windows GNU Rust 1.91.1 compiler via `rustup` by default (unless `EUK_RUSTC` is explicitly supplied). These corrections have been syntax-checked in the packaging environment; they still require execution on the user machine.

## Known limitations

- The G1 inventory supplies BAR base/type but no size. G2 implements pure mask decoding and a reversible, quiescence-gated probe contract; no hardware probe backend is enabled by default.
- The E3 mapping adapter is compiled only when the opt-in G2 kernel build is run. It uses the new `map_4k_device` path and requires an unsafe `UncachedPatConfigured` token proving PAT entry 3 is UC on all relevant CPUs. This packaging environment could not type-check it because Rust is unavailable.
- The DMA backend contract distinguishes CPU physical and device-visible addresses and requires zeroing, but no real allocator/IOMMU/cache-maintenance backend is introduced.
- Bus mastering is explicitly denied. No device activation or driver startup is performed.
- The corrected host tests are present but have not been executed in the packaging environment because `rustc` is unavailable. Do not mark G2 production-ready until G1/G2 host tests, no_std compilation, the pinned kernel build and relevant QEMU checks pass.
