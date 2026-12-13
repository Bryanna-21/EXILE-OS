#!/usr/bin/env python3
"""Run K3 host regressions and compile the opt-in no_std integration graph."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SCRIPTS = (
    "audit_k3.py",
    "audit_g5.py",
    "test_k3_ipc_runtime.py",
    "test_g4.py",
    "test_b4.py",
    "test_g5.py",
)


def run(command, env=None):
    print("+", " ".join(map(str, command)), flush=True)
    subprocess.run(command, cwd=ROOT, check=True, env=env)


def main():
    for script in SCRIPTS:
        path = ROOT / "scripts" / script
        if not path.is_file():
            raise SystemExit(f"K3 suite missing required script: {path}")
        print(f"\\n=== K3: {script} ===", flush=True)
        env = dict(os.environ)
        if script == "test_b4.py":
            env["EUK_SKIP_B4_FORMAT_CHECK"] = "1"
        run([sys.executable, str(path)], env=env)

    # Compile only: this does not enter ring 3, load a process CR3, or change boot.
    with tempfile.TemporaryDirectory(prefix="euk-k3-build-") as temporary:
        run([
            sys.executable, str(ROOT / "scripts" / "build.py"),
            "--k3", "--output", str(Path(temporary) / "image"),
        ])

    print("\\nK3 host regressions and no_std integration build passed.", flush=True)
    print("Ring-3 QEMU and hardware runtime acceptance remain blocked/unclaimed.", flush=True)


if __name__ == "__main__":
    main()
