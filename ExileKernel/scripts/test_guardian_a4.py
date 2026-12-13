#!/usr/bin/env python3
"""Compile GUARDIAN A4 as no_std and run its isolated host tests."""
from __future__ import annotations
import json, os, pathlib, shutil, subprocess, tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
RUSTC = os.environ.get("RUSTC", "rustc")

def harness(testing: bool) -> str:
    lines = ["#![allow(dead_code, unused_imports)]"]
    if not testing:
        lines.insert(0, "#![no_std]")
    else:
        lines.append("extern crate std;")
    modules = (
        ("bootinfo", "bootinfo.rs"), ("memory", "memory.rs"),
        ("range", "range.rs"), ("memmap_norm", "memmap_norm.rs"),
        ("boot_foundation", "boot_foundation.rs"),
        ("guardian", "guardian/mod.rs"), ("guardian_a2", "guardian_a2/mod.rs"),
        ("guardian_a3", "guardian_a3/mod.rs"), ("guardian_a4", "guardian_a4/mod.rs"),
    )
    for name, relative in modules:
        lines.append(f"#[path = {json.dumps((SRC / relative).resolve().as_posix())}] mod {name};")
    return "\n".join(lines) + "\n"

def run(command: list[str]) -> None:
    print("+", " ".join(command), flush=True)
    subprocess.run(command, cwd=ROOT, check=True)

def main() -> None:
    compiler = shutil.which(RUSTC)
    if compiler is None:
        raise SystemExit(f"rustc not found ({RUSTC!r}); use pinned GitHub Actions runner")
    print(subprocess.check_output([compiler, "--version"], text=True).strip())
    with tempfile.TemporaryDirectory(prefix="guardian-a4-") as tmp:
        directory = pathlib.Path(tmp)
        lib_source = directory / "guardian_a4_nostd.rs"
        lib_source.write_text(harness(False), encoding="utf-8")
        run([compiler, "--edition=2024", "--crate-name", "guardian_a4_nostd",
             "--crate-type", "lib", "-D", "warnings", str(lib_source),
             "-o", str(directory / "libguardian_a4.rlib")])
        test_source = directory / "guardian_a4_tests.rs"
        test_source.write_text(harness(True), encoding="utf-8")
        binary = directory / ("guardian_a4_tests.exe" if os.name == "nt" else "guardian_a4_tests")
        run([compiler, "--edition=2024", "--crate-name", "guardian_a4_tests",
             "--test", "-D", "warnings", str(test_source), "-o", str(binary)])
        run([str(binary), "guardian_a4::"])
    print("GUARDIAN A4: no_std compile and host tests passed")

if __name__ == "__main__":
    main()
