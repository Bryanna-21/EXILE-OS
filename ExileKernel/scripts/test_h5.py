#!/usr/bin/env python3
"""Compile and run real H1/H2/H3/H5 source tests with the pinned host Rust compiler."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
RUSTC = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")
if not RUSTC:
    raise SystemExit("rustc not found; install the repository-pinned Rust 1.91.1 toolchain")
version = subprocess.check_output([RUSTC, "--version"], text=True).strip()
if not version.startswith("rustc 1.91.1 ") and os.environ.get("EUK_ALLOW_UNPINNED_RUSTC") != "1":
    raise SystemExit(f"expected Rust 1.91.1, found {version}")

def path_literal(path):
    return path.resolve().as_posix().replace('"', '\\"')

modules = {
    "frame_alloc": "src/frame_alloc.rs",
    "h2": "src/h2/mod.rs",
    "h3": "src/h3/mod.rs",
    "h5": "src/h5/mod.rs",
}
declarations = "#![allow(dead_code)]\n" + "".join(
    f'#[path = "{path_literal(ROOT / rel)}"] pub mod {name};\n'
    for name, rel in modules.items()
)
with tempfile.TemporaryDirectory(prefix="euk-h5-host-") as td:
    td = Path(td)
    source = td / "h5_host.rs"
    binary = td / ("h5-tests.exe" if os.name == "nt" else "h5-tests")
    source.write_text(declarations, encoding="utf-8")
    subprocess.run([RUSTC, "--edition=2024", "--test", "-D", "warnings",
                    str(source), "-o", str(binary)], check=True)
    listed = subprocess.check_output([str(binary), "--list", "--format=terse"], text=True).splitlines()
    counts = {prefix: sum(line.startswith(prefix) for line in listed)
              for prefix in ("frame_alloc::tests::", "h2::", "h3::tests::", "h5::tests::")}
    if counts["h5::tests::"] < 7 or counts["h3::tests::"] < 18:
        raise SystemExit(f"incomplete test inventory: {counts}")
    print("Test inventory:", counts, flush=True)
    subprocess.run([str(binary), "--test-threads=1"], check=True,
                   env={**os.environ, "RUST_MIN_STACK": str(16 * 1024 * 1024)})
print("H1/H2/H3/H5 production-source host test suite passed")
