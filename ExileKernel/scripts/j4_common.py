"""Shared actual-source J4 Rust harness helpers."""
from pathlib import Path
import os
import subprocess

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src" / "j4"

def rustc_path():
    return os.environ.get("EUK_RUSTC", "rustc")

def compile_rust(output: Path, test: bool):
    output.mkdir(parents=True, exist_ok=True)
    harness = output / ("j4_tests.rs" if test else "j4_nostd.rs")
    if test:
        harness.write_text(
            "#![allow(dead_code)]\n#[path = \"" + str(SRC / "mod.rs") + "\"] mod j4;\n",
            encoding="utf-8",
        )
        command = [rustc_path(), "--edition=2024", "--test", "-D", "warnings", "-A", "dead_code", str(harness), "-o", str(output / "j4-tests")]
    else:
        harness.write_text(
            "#![no_std]\n#![allow(dead_code)]\n#[path = \"" + str(SRC / "mod.rs") + "\"] pub mod j4;\n",
            encoding="utf-8",
        )
        command = [rustc_path(), "--edition=2024", "--crate-type=lib", "-D", "warnings", "-A", "dead_code", "--cfg", "j4_standalone", str(harness), "-o", str(output / "libj4_nostd.rlib")]
    subprocess.run(command, check=True, cwd=ROOT)
    return output / "j4-tests"
