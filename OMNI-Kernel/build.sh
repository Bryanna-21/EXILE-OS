#!/usr/bin/env bash
# Independent OMNI x86-64 image entry point.
# Requires the bare-metal Rust target by default; no Serenity CMake/toolchain is used.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TARGET="${OMNI_TARGET:-x86_64-unknown-none}"
HAS_TARGET=0
for arg in "$@"; do
    if [ "$arg" = "--target" ]; then HAS_TARGET=1; break; fi
done

if ! command -v rustc >/dev/null 2>&1 || ! command -v gcc >/dev/null 2>&1 || ! command -v ld >/dev/null 2>&1; then
    echo "OMNI build requires rustc, gcc and ld on PATH." >&2
    exit 2
fi

if [ "$HAS_TARGET" -eq 0 ]; then
    LIBDIR="$(rustc --print target-libdir --target "$TARGET" 2>/dev/null || true)"
    if [ -z "$LIBDIR" ] || ! compgen -G "$LIBDIR/libcore-*.rlib" >/dev/null; then
        echo "Rust target '$TARGET' is not installed." >&2
        echo "Install it with: rustup target add $TARGET" >&2
        exit 2
    fi
    exec "$ROOT/OMNI-Kernel-Batch-8/scripts/build.sh" --target "$TARGET" "$@"
fi

exec "$ROOT/OMNI-Kernel-Batch-8/scripts/build.sh" "$@"
