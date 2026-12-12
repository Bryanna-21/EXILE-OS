# EUK kernel toolchain

This document records the toolchain contract used by the checked-in build and CI
configuration. The kernel build is freestanding and does not use Cargo dependency
resolution.

## Pinned Rust compiler

- Rust compiler: **1.91.1**.
- Rust edition: **2024** for the kernel source and current host-test harnesses.
- Kernel target: **x86_64-unknown-none**.
- Required target library: install the target with rustup for the pinned compiler.
- The repository build script rejects another compiler version unless the caller
  explicitly sets `EUK_ALLOW_UNPINNED_RUSTC=1`. Such a build is not reproducible
  against the pinned toolchain and must be reported as an override.
- `EUK_TARGET=host` is a host-compilation convenience only; it is not evidence of
  a freestanding x86-64 kernel build.
- `EUK_RUSTC`, `EUK_HOST_RUSTC`, and `EUK_SYSROOT` may be supplied explicitly
  by CI to select the pinned compiler and sysroot.

Install the compiler and target with:

```sh
rustup toolchain install 1.91.1 --profile minimal
rustup target add x86_64-unknown-none --toolchain 1.91.1
rustup component add rustfmt clippy --toolchain 1.91.1
```

## Native build tools

The x86-64 image build also requires a C compiler for the assembly entry point
and GNU-compatible linker/binutils. The repository build and validation workflows
use GCC, binutils, and the pinned Rust compiler.

QEMU, GRUB tooling, xorriso, and mtools are required only for the corresponding
boot/image validation stages. Host unit tests do not establish boot success.

## Dependency policy

- Do not add a Cargo manifest or external Rust crate dependency for the kernel.
- Keep kernel code `#![no_std]`; use `core` and the repository's fixed-capacity
  data structures.
- Do not download or resolve mutable dependencies during a kernel build.
- Keep host-test compilation separate from the native `x86_64-unknown-none`
  build and from QEMU/real-hardware evidence.
