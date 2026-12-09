# Exile OS Toolchain

This directory defines the reproducible **x86-64 Exile OS validation and bare-metal build
environment**. It is not a SerenityOS toolchain and does not add a Serenity dependency.

## Pinned toolchain

The Docker image is built from the dated Ubuntu Noble base image
`ubuntu:noble-20261024.1` and installs the versions recorded by
`Meta/Experiments/OMNI-Kernel-Batch-10/toolchain.pin`:

| Component | Pin / requirement |
|---|---|
| Rust compiler | `1.91.1` |
| Rust target | `x86_64-unknown-none` |
| Rust components | `rustfmt`, `clippy` |
| Zig | `0.15.2` (official archive SHA-256 checked during image build) |
| C/C++ and ELF tools | GCC, G++, Clang, GNU ld, objcopy |
| Runtime/image tools | QEMU x86-64 + AArch64, GRUB rescue, xorriso |
| Scripting | Python 3 |

The image currently targets **linux/amd64**. The Ubuntu base uses a dated release tag;
the Rust and Zig versions are explicitly pinned. Ubuntu package versions are resolved
from that base image's configured Noble repositories at build time, so this image is
version-pinned for the project toolchain but is not claimed to be a byte-for-byte
reproducible OCI image.

## Build the image

From the repository root:

```sh
docker build --pull -f Toolchain/Dockerfile -t exile-toolchain:local .
```

Check the installed tools:

```sh
docker run --rm exile-toolchain:local
```

## Validate a checkout

Mount a clean repository checkout at `/workspace`:

```sh
docker run --rm -v "$PWD:/workspace" -w /workspace exile-toolchain:local \
  sh -euc 'exile-toolchain-check &&
    python3 Meta/Exile/build/exile_build.py preflight &&
    python3 Meta/Exile/validation/exile_validate.py --out /tmp/exile-env --only env'
```

Run the pinned bare-metal build smoke test:

```sh
docker run --rm -v "$PWD:/workspace" -w /workspace exile-toolchain:local \
  sh -euc 'python3 Meta/Exile/build/exile_build.py build \
    --out /tmp/exile-build-smoke --variants base'
```

The validation scripts are authoritative about their evidence. A successful image build
or toolchain check proves tool availability; it does **not** prove that every kernel
variant builds or boots. QEMU runtime claims require the corresponding validation stages
to pass.

## Environment check

`exile-toolchain-check` verifies the pinned Rust compiler, installed freestanding target,
pinned Zig version, and required compiler, linker, emulator, GRUB and ISO commands. It
exits non-zero if any required component is missing or mismatched.
