#!/usr/bin/env python3
"""Compile and run the A3 boot-authorization bridge tests and no_std check."""
from __future__ import annotations

import os
import pathlib
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
RUSTC = os.environ.get("RUSTC", "rustc")


def source(testing: bool) -> str:
    lines = ["#![allow(dead_code, unused_imports)]"]
    if not testing:
        lines.insert(0, "#![no_std]")
    else:
        lines.append("extern crate std;")
    for name, path in (
        ("bootinfo", "bootinfo.rs"),
        ("memory", "memory.rs"),
        ("range", "range.rs"),
        ("memmap_norm", "memmap_norm.rs"),
        ("boot_foundation", "boot_foundation.rs"),
        ("guardian", "guardian/mod.rs"),
        ("guardian_a3", "guardian_a3/mod.rs"),
    ):
        lines.append(f'#[path = "{(SRC / path).resolve().as_posix()}"] mod {name};')
    return "\n".join(lines) + "\n"


def run(command: list[str]) -> None:
    print("+", " ".join(command), flush=True)
    subprocess.run(command, cwd=ROOT, check=True)


def main() -> None:
    compiler = shutil.which(RUSTC)
    if compiler is None:
        raise SystemExit(f"rustc not found ({RUSTC!r}); use the pinned GitHub Actions runner")
    print(subprocess.check_output([compiler, "--version"], text=True).strip())
    with tempfile.TemporaryDirectory(prefix="guardian-a3-") as tmp:
        tmp_path = pathlib.Path(tmp)
        library_source = tmp_path / "guardian_a3_nostd.rs"
        library_source.write_text(source(False), encoding="utf-8")
        run([
            compiler, "--edition=2024", "--crate-name", "guardian_a3_nostd",
            "--crate-type", "lib", "-D", "warnings", str(library_source),
            "-o", str(tmp_path / "libguardian_a3.rlib"),
        ])
        test_source = tmp_path / "guardian_a3_tests.rs"
        test_source.write_text(source(True), encoding="utf-8")
        binary = tmp_path / ("guardian_a3_tests.exe" if os.name == "nt" else "guardian_a3_tests")
        run([
            compiler, "--edition=2024", "--crate-name", "guardian_a3_tests",
            "--test", "-D", "warnings", str(test_source), "-o", str(binary),
        ])
        run([str(binary)])
    print("GUARDIAN A3: no_std compile and host tests passed")


if __name__ == "__main__":
    main()
