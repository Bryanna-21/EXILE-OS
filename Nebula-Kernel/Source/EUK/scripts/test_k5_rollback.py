#!/usr/bin/env python3
"""Focused host tests for K5 rollback and update-transaction policy modules; no cryptographic/storage backend is certified."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
FILTERS = ["rollback_guard::tests","update_transaction::tests"]


def main() -> None:
    rustc = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")
    if not rustc:
        raise SystemExit("rustc not found; activate the pinned Rust 1.91.1 toolchain")
    with tempfile.TemporaryDirectory(prefix="euk-k5-focused-") as temporary:
        binary = Path(temporary) / "k5-focused-tests"
        subprocess.run(
            [rustc, "--edition=2024", "--test", str(ROOT / "src/k5/mod.rs"), "-o", str(binary)],
            cwd=ROOT, check=True,
        )
        listing = subprocess.run(
            [str(binary), "--list", "--format=terse"],
            cwd=ROOT, check=True, capture_output=True, text=True,
        ).stdout
        for prefix in FILTERS:
            count = sum(line.startswith(prefix + "::") for line in listing.splitlines())
            if count == 0:
                raise SystemExit("missing K5 focused test group: " + prefix)
            print(f"== {prefix}: {count} tests", flush=True)
            subprocess.run(
                [str(binary), prefix, "--test-threads=1"],
                cwd=ROOT, check=True,
                env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
            )
    print("K5 focused policy tests passed; release authorization remains blocked.", flush=True)


if __name__ == "__main__":
    main()
