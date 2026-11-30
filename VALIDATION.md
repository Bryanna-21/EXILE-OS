# Required validation on the pinned Nexus environment

Run from the repository root, after applying and reviewing the integration changes:

```bash
git status --short
git rev-parse HEAD
git branch --show-current
rustc +1.91.1 --version
rustfmt +1.91.1 --version
python3 ExileKernel/scripts/test.py
python3 ExileKernel/scripts/check.py
python3 ExileKernel/scripts/build.py
python3 ExileKernel/scripts/boot_test.py
```

Also run the E3 VM host tests as a dedicated test target. The existing `scripts/test.py` baseline harness does not, by itself, establish that every module in `e3/vm` is compiled and tested.

Expected checks:
- Host unit tests: all E3 VM modules included, rollback/failure injection exercised.
- Warnings-denied `no_std` compile: pass.
- `rustfmt --check`: pass.
- Pinned Rust 1.91.1 `x86_64-unknown-none` kernel build: pass.
- ELF validation: ELF64 x86-64, Multiboot header placement/checksum, entry bounds, static linkage, no unexpected undefined symbols.
- QEMU/serial boot matrix: pass.
- CR3: bootstrap value unchanged; no load of the newly-created root.
- No hardware capability is inferred from host tests.

Do not report any check as passed unless its command completed successfully and its output was retained.
