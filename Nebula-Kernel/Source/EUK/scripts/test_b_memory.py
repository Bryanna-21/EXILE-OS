#!/usr/bin/env python3
"""Run the B-series memory validation ladder using the repository's real test suites."""
from __future__ import annotations

import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
PYTHON = sys.executable
ENV = os.environ.copy()


def run(script: str) -> None:
    path = ROOT / "scripts" / script
    if not path.is_file():
        raise SystemExit(f"missing validation script: {path}")
    print(f"\n== B-memory validation: {script}", flush=True)
    subprocess.run([PYTHON, str(path)], cwd=ROOT, env=ENV, check=True)


def main() -> int:
    # The static audit checks integration boundaries; the remaining commands execute
    # the existing behavioural suites instead of replacing them with name-presence checks.
    run("audit_b_memory.py")
    run("test_b.py")
    run("test.py")
    run("test_h2.py")
    run("test_h3.py")
    run("test_u2.py")
    print("\nB-SERIES MEMORY VALIDATION LADDER PASSED", flush=True)
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.returncode)
