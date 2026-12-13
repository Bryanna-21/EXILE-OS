#!/usr/bin/env python3
"""Compile the isolated GUARDIAN A5 policy as no_std and run its host tests."""
from __future__ import annotations
import os
import pathlib
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
RUSTC = os.environ.get("RUSTC", "rustc")
SOURCE = ROOT / "src/guardian_a5/mod.rs"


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
        library.write_text(
            "#![no_std]\n#![allow(dead_code)]\n"
            f'#[path = "{SOURCE.resolve().as_posix()}"] mod guardian_a5;\n',
            encoding="utf-8",
        )
        run([compiler, "--edition=2024", "--crate-name", "guardian_a5_nostd",
             "--crate-type", "lib", "-D", "warnings", str(library),
             "-o", str(directory / "libguardian_a5.rlib")])
        tests = directory / "guardian_a5_tests.rs"
        tests.write_text(
            "#![allow(dead_code)]\n"
            f'#[path = "{SOURCE.resolve().as_posix()}"] mod guardian_a5;\n',
            encoding="utf-8",
        )
        binary = directory / ("guardian_a5_tests.exe" if os.name == "nt" else "guardian_a5_tests")
        run([compiler, "--edition=2024", "--crate-name", "guardian_a5_tests",
             "--test", "-D", "warnings", str(tests), "-o", str(binary)])
        run([str(binary), "guardian_a5::"])
    print("GUARDIAN A5: no_std compile and host tests passed")


if __name__ == "__main__":
    main()
