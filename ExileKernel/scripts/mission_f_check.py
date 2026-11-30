#!/usr/bin/env python3
"""Static bundle sanity checks; not a Rust compiler or kernel validator."""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
BASE = Path(__file__).resolve().parents[1] / "src/e3/vm/mission_f"
required = [
    BASE / "hardware.rs",
    BASE / "inactive_tlb.rs",
    BASE / "mapped_window.rs",
    BASE / "root_policy.rs",
    BASE / "boot_selftest.rs",
]
missing = [str(p) for p in required if not p.is_file()]
if missing:
    print("missing:", *missing, sep="\n")
    sys.exit(1)
for path in BASE.rglob("*.rs"):
    data = path.read_text(encoding="utf-8")
    if "mov cr3" in data.lower() or "write_cr3" in data.lower():
        raise SystemExit(f"forbidden CR3 activation token found in {path}")
print(f"Mission F bundle static check: {len(list(BASE.rglob('*.rs')))} Rust files present")
print("This check does not establish Rust compilation or hardware correctness.")
