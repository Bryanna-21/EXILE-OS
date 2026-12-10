#!/usr/bin/env python3
"""Compile the real H1/H2/H3/H5 dependency closure for x86_64-unknown-none."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
RUSTC = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")
if not RUSTC:
    raise SystemExit("rustc not found")
version = subprocess.check_output([RUSTC, "--version"], text=True).strip()
if not version.startswith("rustc 1.91.1 ") and os.environ.get("EUK_ALLOW_UNPINNED_RUSTC") != "1":
    raise SystemExit(f"expected Rust 1.91.1, found {version}")
modules = ("frame_alloc", "h2", "h3", "h5")
def source_path(name):
    p = ROOT / "src" / name
    return p / "mod.rs" if name in ("h2", "h3", "h5") else p.with_suffix(".rs")
decls = "".join(f'#[path = r#"{source_path(n).resolve().as_posix()}"#] pub mod {n};\n' for n in modules)
with tempfile.TemporaryDirectory(prefix="euk-h5-nostd-") as td:
    td = Path(td)
    src = td / "nostd.rs"
    src.write_text("#![no_std]\n#![deny(warnings)]\n#![allow(dead_code)]\n" + decls, encoding="utf-8")
    subprocess.run([RUSTC, "--edition=2024", "--target", "x86_64-unknown-none",
                    "--crate-type=lib", "--emit=metadata", "-D", "warnings",
                    "--cfg", "euk_h5", str(src), "-o", str(td / "h5.rmeta")], check=True)
print("H1/H2/H3/H5 warnings-denied x86_64-unknown-none no_std compile passed")
