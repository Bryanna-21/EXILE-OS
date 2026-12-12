#!/usr/bin/env python3
"""Run the K4 architecture/ownership audit; runtime evidence is separate."""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
subprocess.run(
    [sys.executable, str(ROOT / "scripts" / "audit_k4.py")],
    cwd=ROOT,
    check=True,
)
print("K4 architecture-validation foundation passed; QEMU/hardware acceptance remains pending.")
