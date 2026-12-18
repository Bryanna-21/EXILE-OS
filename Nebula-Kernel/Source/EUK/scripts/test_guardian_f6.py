#!/usr/bin/env python3
"""Run the complete GUARDIAN A1-F5 validation ladder for F6."""
from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPTS = (
    "test_guardian_a1.py",
    "test_guardian_a2.py",
    "test_guardian_a3.py",
    "test_guardian_a4.py",
    "test_guardian_a5.py",
    "test_guardian_b.py",
    "test_guardian_c.py",
    "test_guardian_d.py",
    "test_guardian_e.py",
    "test_guardian_f.py",
    "test_guardian_f5.py",
)

def main() -> None:
    for name in SCRIPTS:
        script = ROOT / "scripts" / name
        if not script.is_file():
            raise SystemExit(f"required validation runner missing: {script}")
        print(f"\n=== GUARDIAN F6 regression stage: {name} ===", flush=True)
        subprocess.run([sys.executable, str(script)], cwd=ROOT, check=True)
    print("\nGUARDIAN F6: all A1-F5 no_std and host regression stages passed")

if __name__ == "__main__":
    main()
