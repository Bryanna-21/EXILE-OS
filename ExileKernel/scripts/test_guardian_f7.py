#!/usr/bin/env python3
"""Run the full GUARDIAN A1-F6 release acceptance ladder."""
from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
STAGES = (
    ("F6 source audit", "audit_guardian_f6.py"),
    ("A1-F6 regression ladder", "test_guardian_f6.py"),
)

def main() -> None:
    for label, script in STAGES:
        path = ROOT / "scripts" / script
        if not path.is_file():
            raise SystemExit(f"required release stage missing: {path}")
        print(f"\n=== GUARDIAN F7: {label} ===", flush=True)
        subprocess.run([sys.executable, str(path)], cwd=ROOT, check=True)
    print("\nGUARDIAN F7: all release acceptance stages passed")

if __name__ == "__main__":
    main()
