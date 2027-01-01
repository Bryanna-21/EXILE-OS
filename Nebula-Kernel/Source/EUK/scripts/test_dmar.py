#!/usr/bin/env python3
"""Compile and run the real ACPI module host tests, including DMAR parsing."""

import os
import pathlib
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
RUSTC = os.environ.get("EUK_HOST_RUSTC", "rustc")
ACPI = ROOT / "src" / "acpi" / "mod.rs"

with tempfile.TemporaryDirectory(prefix="nebula-acpi-tests-") as temporary:
    work = pathlib.Path(temporary)
    wrapper = work / "acpi_tests.rs"
    executable = work / "acpi-tests"
    wrapper.write_text(
        f'#[path = "{ACPI.as_posix()}"]\nmod acpi;\n',
        encoding="utf-8",
    )

    subprocess.run(
        [RUSTC, "--edition=2024", "--test", str(wrapper), "-o", str(executable)],
        check=True,
    )
    result = subprocess.run(
        [str(executable), "--test-threads=1"],
        capture_output=True,
        text=True,
    )
    print(result.stdout, end="", flush=True)
    if result.returncode != 0:
        print(result.stderr, end="", flush=True)
        raise SystemExit("ACPI host tests FAILED")

print("ACPI host tests PASS, including DMAR structure and device-scope validation.")
