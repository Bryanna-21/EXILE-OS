#!/usr/bin/env python3
"""Compile the isolated GUARDIAN A5 policy as no_std and run its host tests."""
from __future__ import annotations
import json
import os
import pathlib
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
RUSTC = os.environ.get("RUSTC", "rustc")
SOURCE = SRC / "guardian_a5/mod.rs"
MODULES = (
    ("bootinfo", "bootinfo.rs"), ("memory", "memory.rs"),
    ("range", "range.rs"), ("memmap_norm", "memmap_norm.rs"),
    ("boot_foundation", "boot_foundation.rs"),
    ("guardian", "guardian/mod.rs"), ("guardian_a2", "guardian_a2/mod.rs"),
    ("guardian_a3", "guardian_a3/mod.rs"), ("guardian_a4", "guardian_a4/mod.rs"),
    ("guardian_a5", "guardian_a5/mod.rs"),
)


def harness(testing: bool) -> str:
    lines = ["#![allow(dead_code, unused_imports)]"]
    if testing:
        lines.append("extern crate std;")
    else:
        lines.insert(0, "#![no_std]")
    for name, relative in MODULES:
        lines.append(f"#[path = {json.dumps((SRC / relative).resolve().as_posix())}] mod {name};")
    return "\n".join(lines) + "\n"


def run(command: list[str]) -> None:
    print("+", " ".join(command), flush=True)
    subprocess.run(command, cwd=ROOT, check=True)


def main() -> None:
    compiler = shutil.which(RUSTC)
    if compiler is None:
        raise SystemExit(f"rustc not found ({RUSTC!r}); use the pinned GitHub Actions runner")
    print(subprocess.check_output([compiler, "--version"], text=True).strip())
    with tempfile.TemporaryDirectory(prefix="guardian-a5-") as temporary:
        directory = pathlib.Path(temporary)
        library = directory / "guardian_a5_nostd.rs"
        library.write_text(harness(False), encoding="utf-8")
        run([compiler, "--edition=2024", "--crate-name", "guardian_a5_nostd",
             "--crate-type", "lib", "-D", "warnings", str(library),
             "-o", str(directory / "libguardian_a5.rlib")])
        tests = directory / "guardian_a5_tests.rs"
        tests.write_text(harness(True), encoding="utf-8")
        binary = directory / ("guardian_a5_tests.exe" if os.name == "nt" else "guardian_a5_tests")
        run([compiler, "--edition=2024", "--crate-name", "guardian_a5_tests",
             "--test", "-D", "warnings", str(tests), "-o", str(binary)])
        run([str(binary), "guardian_a5::"])
    print("GUARDIAN A5: no_std compile and host tests passed")


if __name__ == "__main__":
    main()
