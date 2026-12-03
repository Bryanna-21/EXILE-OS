# G4 validation instructions and limits

Apply this package to the U1-based `euk/mission-g4-elf-executable-loading` branch from the repository root, then run:

```sh
python3 apply_g4.py
python3 ExileKernel/scripts/test.py
python3 ExileKernel/scripts/build.py --g4 --output ExileKernel/build/g4
python3 ExileKernel/scripts/g4_qemu_test.py
```

`test.py` includes the G4 static audit, G4 host tests and no_std metadata compile. The build command uses the repository's pinned Rust 1.91.1 and `x86_64-unknown-none` defaults; do not set `EUK_ALLOW_UNPINNED_RUSTC=1` or `EUK_TARGET=host` for release validation.

The package-review environment did not contain Rust or QEMU. Consequently, Rust tests, pinned bare-metal compilation, linker validation and QEMU were not executed in this review. The QEMU-status script currently reports an explicit SKIP because Ring-3 exception-entry SWAPGS and a boot-wired user ELF fixture are not implemented. No user-mode execution or hardware validation is claimed.
