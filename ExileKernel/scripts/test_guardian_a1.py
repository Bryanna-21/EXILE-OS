#!/usr/bin/env python3
"""Compile and run GUARDIAN A1 host tests and a separate no_std library check.

Uses only Python's standard library and the rustc already supplied by CI.
No Cargo manifest, dependencies, local installation, QEMU, or hardware are used.
"""
from __future__ import annotations

import json
import os
import pathlib
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
KERNEL = ROOT / "src"
RUSTC = os.environ.get("RUSTC", "rustc")

MODULES = (
    ("bootinfo", "bootinfo.rs"),
    ("memory", "memory.rs"),
    ("range", "range.rs"),
    ("memmap_norm", "memmap_norm.rs"),
    ("boot_foundation", "boot_foundation.rs"),
    ("guardian", "guardian/mod.rs"),
)


def harness(testing: bool) -> str:
    lines = ["#![allow(dead_code, unused_imports)]"]
    if not testing:
        lines.insert(0, "#![no_std]")
    if testing:
        lines.append("extern crate std;")
    for name, relative in MODULES:
        path = (KERNEL / relative).resolve().as_posix()
        lines.append(f"#[path = {json.dumps(path)}] mod {name};")
    return "\n".join(lines) + "\n"


def run(command: list[str]) -> None:
    print("+", " ".join(command), flush=True)
    subprocess.run(command, cwd=ROOT, check=True)


def main() -> None:
    compiler = shutil.which(RUSTC)
    if compiler is None:
        raise SystemExit(
            f"rustc not found ({RUSTC!r}); run this script in the pinned GitHub Actions job"
        )
    print(subprocess.check_output([compiler, "--version"], text=True).strip())

    with tempfile.TemporaryDirectory(prefix="guardian-a1-") as tmp:
        tmp_path = pathlib.Path(tmp)

        # Production-only compile: proves the complete A1 surface builds without std.
        library_source = tmp_path / "guardian_a1_nostd.rs"
        library_source.write_text(harness(testing=False), encoding="utf-8")
        library = tmp_path / "libguardian_a1_nostd.rlib"
        run([
            compiler, "--edition=2024", "--crate-name", "guardian_a1_nostd",
            "--crate-type", "lib", "-D", "warnings",
            str(library_source), "-o", str(library),
        ])

        # Host tests include A1 plus the exact repository handoff dependencies.
        test_source = tmp_path / "guardian_a1_tests.rs"
        test_source.write_text(harness(testing=True), encoding="utf-8")
        test_binary = tmp_path / ("guardian_a1_tests.exe" if os.name == "nt" else "guardian_a1_tests")
        run([
            compiler, "--edition=2024", "--crate-name", "guardian_a1_tests",
            "--test", "-D", "warnings", str(test_source), "-o", str(test_binary),
        ])
        run([str(test_binary)])

    print("GUARDIAN A1: no_std compile and host tests passed")


if __name__ == "__main__":
    main()
