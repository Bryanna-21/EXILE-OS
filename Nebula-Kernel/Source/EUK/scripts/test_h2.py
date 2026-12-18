#!/usr/bin/env python3
"""Run the H2 ownership tests against the repository's real H1 allocator source."""
from pathlib import Path
import os, subprocess, tempfile
ROOT = Path(__file__).resolve().parents[1]
rustc = os.environ.get("EUK_HOST_RUSTC", "rustc")
with tempfile.TemporaryDirectory(prefix="euk-h2-") as td:
    td = Path(td)
    root = td / "h2_test_root.rs"
    root.write_text(
        "#![allow(dead_code)]\n"
        f'#[path = r#"{ROOT / "src" / "frame_alloc.rs"}"#] pub mod frame_alloc;\n'
        f'#[path = r#"{ROOT / "src" / "h2" / "mod.rs"}"#] pub mod h2;\n',
        encoding="utf-8")
    binary = td / "h2-tests"
    subprocess.run([rustc, "--edition=2024", "--test", "-D", "warnings", str(root), "-o", str(binary)], check=True)
    subprocess.run([str(binary), "--test-threads=1"], check=True)
    nostd = td / "h2_nostd.rs"
    nostd.write_text("#![no_std]\n#![deny(warnings)]\n" + "#[allow(dead_code)]\n" +
        f'#[path = r#"{ROOT / "src" / "frame_alloc.rs"}"#] pub mod frame_alloc;\n' +
        f'#[path = r#"{ROOT / "src" / "h2" / "mod.rs"}"#] pub mod h2;\n', encoding="utf-8")
    subprocess.run([rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata", "-D", "warnings", str(nostd), "-o", str(td / "h2.rmeta")], check=True)
print("H2 host tests and no_std compilation passed.")
