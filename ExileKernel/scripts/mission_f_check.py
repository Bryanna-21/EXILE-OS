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
    BASE / "fault_inject.rs",
    BASE / "hw_selftest.rs",
]
KERNEL_HOOK = Path(__file__).resolve().parents[1] / "src/vm_selftest.rs"
required.append(KERNEL_HOOK)
missing = [str(p) for p in required if not p.is_file()]
if missing:
    print("missing:", *missing, sep="\n")
    sys.exit(1)
import re

# The inactive address space must never be activated or flushed by instruction.
# Reading CR3 (`mov reg, cr3`) is allowed only in the kernel hook, to prove the
# active root did not change; any write form is forbidden everywhere.
FORBIDDEN = [
    r"mov\s+cr3", r"write_cr3", r"\binvlpg\b", r"\binvpcid\b", r"\bwrmsr\b",
    r"\blgdt\b", r"\blidt\b", r"cr3\s*,",
]
for path in [*BASE.rglob("*.rs"), KERNEL_HOOK]:
    # Strip comments so documentation may name what the code must not do.
    data = re.sub(r"//[^\n]*", "", path.read_text(encoding="utf-8")).lower()
    for pattern in FORBIDDEN:
        if re.search(pattern, data):
            raise SystemExit(f"forbidden activation/flush token /{pattern}/ found in {path}")
    if path != KERNEL_HOOK and re.search(r"\bcr3\b", data.replace("cr3(", "").replace("cr3>", "")):
        # Types such as `Cr3` are fine in the pure model; a raw register access is not.
        if re.search(r"asm!", data):
            raise SystemExit(f"inline assembly found in pure-model file {path}")
print(f"Mission F bundle static check: {len(list(BASE.rglob('*.rs')))} Rust files present")
print("This check does not establish Rust compilation or hardware correctness.")
