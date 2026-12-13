#!/usr/bin/env python3
"""Run the K4 architecture/ownership audit; runtime evidence is separate."""
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
subprocess.run(
    [sys.executable, str(ROOT / "scripts" / "audit_k4.py")],
    cwd=ROOT,
    check=True,
)
with tempfile.TemporaryDirectory(prefix="euk-k4-") as temporary:
    subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "build.py"), "--k4", "--output", str(Path(temporary) / "kernel")],
        cwd=ROOT,
        check=True,
    )
print("K4 opt-in no_std compile integration passed; QEMU/hardware acceptance remains pending.")
