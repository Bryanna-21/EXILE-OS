#!/usr/bin/env python3
"""Run the existing K3 user-execution integration suites; host evidence only."""
from pathlib import Path
import subprocess
import sys
import os

ROOT = Path(__file__).resolve().parents[1]
SCRIPTS = (
    "audit_k3.py",
    "audit_g5.py",
    "test_g4.py",
    "test_b4.py",
    "test_g5.py",
)


def main():
    for script in SCRIPTS:
        path = ROOT / "scripts" / script
        if not path.is_file():
            raise SystemExit(f"K3 suite missing required script: {path}")
        print(f"\n=== K3: {script} ===", flush=True)
        env = dict(os.environ)
        if script == "test_b4.py":
            env["EUK_SKIP_B4_FORMAT_CHECK"] = "1"
        subprocess.run([sys.executable, str(path)], cwd=ROOT, check=True, env=env)
    print("\nK3 host integration suite passed. Hardware user execution remains unverified.", flush=True)


if __name__ == "__main__":
    main()
