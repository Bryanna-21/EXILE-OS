#!/usr/bin/env python3
"""Run the K5 policy and predecessor-boundary audits; no release is certified."""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
SCRIPTS = ("audit_k1.py", "audit_k2_memory.py", "audit_k2_runtime.py", "audit_j1.py", "audit_j2.py", "audit_j3.py", "audit_j4.py", "audit_j5.py", "audit_k3.py", "audit_k4.py", "audit_k5.py")


def main():
    for name in SCRIPTS:
        path = ROOT / "scripts" / name
        if not path.is_file():
            raise SystemExit("K5 suite missing required script: " + str(path))
        print("\n=== K5 predecessor/release gate: " + name + " ===", flush=True)
        subprocess.run([sys.executable, str(path)], cwd=ROOT, check=True)
    print("\nK5 release-readiness framework passed. Release authorization remains BLOCKED.", flush=True)


if __name__ == "__main__":
    main()
