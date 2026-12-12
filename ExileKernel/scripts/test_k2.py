#!/usr/bin/env python3
from pathlib import Path
import os, subprocess, tempfile
ROOT = Path(__file__).resolve().parents[1]
RUSTC = os.environ.get("EUK_HOST_RUSTC", "rustc")
with tempfile.TemporaryDirectory(prefix="euk-k2-") as directory:
    binary = Path(directory) / "k2-tests"
    harness = ROOT / "scripts" / "k2_harness.rs"
    subprocess.run([RUSTC, "--edition=2021", "--test", str(harness), "-o", str(binary)], check=True)
    subprocess.run([str(binary)], check=True)
print("K2 host tests PASS")
