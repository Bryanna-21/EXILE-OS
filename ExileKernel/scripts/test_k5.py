#!/usr/bin/env python3
"""Run the K5 policy and predecessor-boundary audits; no release is certified."""
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SCRIPTS = ("audit_k1.py", "audit_k2_memory.py", "audit_k2_runtime.py", "audit_j1.py", "audit_j2.py", "audit_j3.py", "audit_j4.py", "audit_j5.py", "audit_k3.py", "audit_k4.py", "audit_k5.py")


def main():
    for name in SCRIPTS:
        path = ROOT / "scripts" / name
        if not path.is_file():
            raise SystemExit("K5 suite missing required script: " + str(path))
        print("\n=== K5 predecessor/release gate: " + name + " ===", flush=True)
        subprocess.run([sys.executable, str(path)], cwd=ROOT, check=True)
    print("\n=== K5 Rust policy unit tests ===", flush=True)
    with tempfile.TemporaryDirectory(prefix="euk-k5-") as temporary:
        binary = Path(temporary) / "k5-policy-tests"
        metadata = Path(temporary) / "k5-policy.rmeta"
        wrapper = Path(temporary) / "k5-root.rs"
        wrapper.write_text('#![allow(dead_code)]\\n#[path = "' + str(ROOT / "src/k5/mod.rs").replace("\\", "\\\\") + '"]\\nmod k5;\\n', encoding="utf-8")
        subprocess.run(["rustc", "--edition=2024", "--test", str(wrapper), "-o", str(binary)], cwd=ROOT, check=True)
        subprocess.run([str(binary)], cwd=ROOT, check=True)
        print("\\n=== K5 no_std metadata compilation ===", flush=True)
        wrapper.write_text('#![no_std]\\n#![allow(dead_code)]\\n#[path = "' + str(ROOT / "src/k5/mod.rs").replace("\\", "\\\\") + '"]\\nmod k5;\\n', encoding="utf-8")
        subprocess.run(["rustc", "--edition=2024", "--crate-type=lib", "--emit=metadata", "-D", "warnings", str(wrapper), "-o", str(metadata)], cwd=ROOT, check=True)
    print("\nK5 recovery policy and predecessor audits passed. Release authorization remains BLOCKED.", flush=True)


if __name__ == "__main__":
    main()
