#!/usr/bin/env python3
"""Compile and run GUARDIAN A2 host tests and a separate no_std library check.

Uses only Python's standard library and the rustc already supplied by CI. No
Cargo manifest, dependencies, QEMU, or hardware are used. A2 depends on A1
(`guardian`) and on the same small set of repository modules A1's harness
uses, so the generated crate roots below mirror `test_guardian_a1.py`.

Fail-closed: a test binary that runs fewer than MIN_A2_TESTS A2 tests, or that
reports anything other than success, fails this script.
"""
from __future__ import annotations

import json
import os
import pathlib
import re
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
KERNEL = ROOT / "src"
RUSTC = os.environ.get("RUSTC", "rustc")
MIN_A2_TESTS = 60

MODULES = (
    ("bootinfo", "bootinfo.rs"),
    ("memory", "memory.rs"),
    ("range", "range.rs"),
    ("memmap_norm", "memmap_norm.rs"),
    ("boot_foundation", "boot_foundation.rs"),
    ("guardian", "guardian/mod.rs"),
    ("guardian_a2", "guardian_a2/mod.rs"),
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


def run(command: list[str], capture: bool = False) -> str:
    print("+", " ".join(command), flush=True)
    result = subprocess.run(
        command, cwd=ROOT, check=True, text=True,
        stdout=subprocess.PIPE if capture else None,
        stderr=subprocess.STDOUT if capture else None,
    )
    if capture:
        print(result.stdout, end="")
        return result.stdout
    return ""


def main() -> None:
    compiler = shutil.which(RUSTC)
    if compiler is None:
        raise SystemExit(
            f"rustc not found ({RUSTC!r}); run this script in the pinned GitHub Actions job"
        )
    print(subprocess.check_output([compiler, "--version"], text=True).strip())

    with tempfile.TemporaryDirectory(prefix="guardian-a2-") as tmp:
        tmp_path = pathlib.Path(tmp)

        # Production-only compile: A2 (and A1) build without std, warnings denied.
        library_source = tmp_path / "guardian_a2_nostd.rs"
        library_source.write_text(harness(testing=False), encoding="utf-8")
        library = tmp_path / "libguardian_a2_nostd.rlib"
        run([
            compiler, "--edition=2024", "--crate-name", "guardian_a2_nostd",
            "--crate-type", "lib", "-D", "warnings",
            str(library_source), "-o", str(library),
        ])

        # Host tests for A2 (A1's own tests are run by test_guardian_a1.py).
        test_source = tmp_path / "guardian_a2_tests.rs"
        test_source.write_text(harness(testing=True), encoding="utf-8")
        test_binary = tmp_path / ("guardian_a2_tests.exe" if os.name == "nt" else "guardian_a2_tests")
        run([
            compiler, "--edition=2024", "--crate-name", "guardian_a2_tests",
            "--test", "-D", "warnings", str(test_source), "-o", str(test_binary),
        ])
        output = run([str(test_binary), "guardian_a2::"], capture=True)

    match = re.search(r"test result: ok\. (\d+) passed; 0 failed", output)
    if match is None:
        raise SystemExit("GUARDIAN A2: host tests did not report success")
    passed = int(match.group(1))
    if passed < MIN_A2_TESTS:
        raise SystemExit(f"GUARDIAN A2: only {passed} tests ran (minimum {MIN_A2_TESTS})")
    print(f"GUARDIAN A2: no_std compile passed; {passed} host tests passed")


if __name__ == "__main__":
    main()
