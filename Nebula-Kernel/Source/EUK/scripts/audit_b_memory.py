#!/usr/bin/env python3
"""B-series memory architecture audit; checks integration and ownership invariants."""
from __future__ import annotations

from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
SRC = ROOT / "src"


def require(ok: bool, message: str) -> None:
    if not ok:
        raise SystemExit("B-memory audit failed: " + message)


B1 = (
    "frame_alloc.rs", "phys_handoff.rs", "heap.rs",
    "page_perms.rs", "virt_addr.rs",
)
B2 = tuple(
    f"e3/vm/{name}.rs"
    for name in (
        "backend", "entry", "frame_source", "geometry", "layout",
        "map", "mod", "region", "space", "table_store", "tlb",
        "translate", "unmap", "walk", "x86_64",
    )
)
for relative in B1 + B2:
    path = SRC / relative
    require(path.is_file() and path.stat().st_size > 100,
            f"missing or non-substantive B1/B2 source: {relative}")

kernel = (SRC / "kernel.rs").read_text(encoding="utf-8")
boot_tail_start = kernel.find("fn boot_tail(")
require(boot_tail_start >= 0, "shared Multiboot/UEFI boot tail missing")
boot_tail_end = kernel.find("\n#[cfg(euk_pci)]", boot_tail_start)
require(boot_tail_end > boot_tail_start, "cannot delimit shared boot tail")
boot_tail = kernel[boot_tail_start:boot_tail_end]

for declaration in (
    "mod e3;", "mod e4;", "mod frame_alloc;", "mod h2;", "mod h3;",
    "mod heap;", "mod heap_backing;", "mod page_perms;", "mod virt_addr;",
    "mod phys_handoff;",
):
    require(declaration in kernel, f"kernel module registration missing: {declaration}")

# Boot ownership must be transferred and checked before heap backing is acquired.
ordered = (
    "phys_handoff::handoff_with_map",
    "frames.check_invariants()",
    "h2::lifecycle::boot_self_check(frames)",
    "heap_backing::acquire",
    "heap.initialize(",
    "heap.audit()",
)
positions = [boot_tail.find(item) for item in ordered]
require(all(position >= 0 for position in positions),
        "boot tail is missing a physical-memory/heap initialization stage")
require(positions == sorted(positions),
        "boot tail memory ownership and heap initialization order changed")
require("KERNEL_HEAP_BACKING) = Some(backing)" in boot_tail,
        "heap backing ownership is not retained for heap lifetime")
require("release_uninitialized(frames)" in boot_tail,
        "heap initialization failure has no backing-frame rollback")

# E3/F4 remain available but do not silently replace the active bootstrap root.
require("mod e3;" in kernel and "mod e4;" in kernel,
        "E3/F4 modules are not part of the kernel build")
require("#[cfg(euk_vm_selftest)]" in kernel and "vm_selftest::run(" in boot_tail,
        "inactive-root E3 hardware self-test is not explicitly gated")
require("#[cfg(euk_high_half)]" in kernel and "hh::activate::<32>" in boot_tail,
        "U2 activation is not explicitly opt-in")
require("h3::" not in kernel,
        "H3 reclamation must not be invoked from the default boot path")

vm_selftest = (SRC / "vm_selftest.rs").read_text(encoding="utf-8")
require("read_cr3()" in vm_selftest and "CR3 unchanged" in vm_selftest,
        "inactive-root self-test must prove the active CR3 did not change")
require(not re.search(r'asm!\(\s*"mov\s+cr3\s*,', vm_selftest),
        "inactive-root self-test must not write CR3")

# H2 is the E3 ownership adapter; raw physical addresses cannot substitute for handles.
h2_source = (SRC / "e3/vm/h2_frame_source.rs").read_text(encoding="utf-8")
for symbol in ("H2Memory", "H2FrameHandoff"):
    require(symbol in h2_source, f"E3/H2 ownership adapter missing {symbol}")
for label, pattern in (
    ("allocate", r"self\s*\.\s*memory\s*\.\s*allocate\s*\("),
    ("validate", r"self\s*\.\s*memory\s*\.\s*validate\s*\("),
    ("owner", r"self\s*\.\s*memory\s*\.\s*owner\s*\("),
    ("release", r"self\s*\.\s*memory\s*\.\s*release\s*\("),
):
    require(re.search(pattern, h2_source) is not None,
            f"E3/H2 ownership adapter missing {label}")
release_match = re.search(r"self\s*\.\s*memory\s*\.\s*release\s*\(", h2_source)
release_at = release_match.start() if release_match else -1
clear_at = h2_source.find("s.handle = None", release_at)
require(release_at >= 0 and clear_at > release_at,
        "H2 source must retain a handle when release fails")

table_store = (SRC / "e3/vm/table_store.rs").read_text(encoding="utf-8")
for symbol in ("zero_table_owned", "release_table_checked", "retry_pending"):
    require(symbol in table_store, f"page-table store missing ownership-safe operation {symbol}")

# The current TLB contract is deliberately local-CPU only; no SMP guarantee is implied.
tlb = (SRC / "e3/vm/tlb.rs").read_text(encoding="utf-8")
require("Local-CPU invalidation only" in tlb,
        "TLB contract no longer states its local-CPU scope")

# Permission and address primitives remain explicit and checked.
perms = (SRC / "page_perms.rs").read_text(encoding="utf-8")
virt = (SRC / "virt_addr.rs").read_text(encoding="utf-8")
require("W^X" in perms and "validate" in perms,
        "page-permission validation/W^X contract missing")
require("NonCanonical" in virt and "checked_add" in virt,
        "virtual-address canonical/overflow checks missing")

# Behavioural suites already in the repository must be part of the B validation ladder.
combined_tests = (ROOT / "scripts" / "test.py").read_text(encoding="utf-8")
for evidence in (
    '"phys_handoff"', '"heap"', '"h2_frame_source"', '"h2_provider"',
    '"e3"', '"e4"', "Mission F4",
):
    require(evidence in combined_tests,
            f"combined host suite no longer covers {evidence}")
for script in (
    "test_b.py", "test_h2.py", "test_h3.py", "test_u2.py",
    "test_f4.py", "test.py",
):
    require((ROOT / "scripts" / script).is_file(),
            f"required existing test runner missing: {script}")

b_runner = (ROOT / "scripts" / "test_b.py").read_text(encoding="utf-8")
require('("h2", "h2/mod.rs")' in b_runner and '("e3", "e3/mod.rs")' in b_runner,
        "focused B runner must compile H2 before the E3 module graph")

# A delivery branch may change only the EUK kernel and its directly related validation/docs.
try:
    changed = subprocess.check_output(
        ["git", "diff", "--name-only", "origin/main...HEAD"],
        cwd=REPO, text=True,
    ).splitlines()
except (FileNotFoundError, subprocess.CalledProcessError):
    changed = []
for path in changed:
    require(not path.startswith("Kernel/"),
            f"legacy Kernel/ tree modified: {path}")
    require(path != "Cargo.toml" and path != "Nebula-Kernel/Source/EUK/Cargo.toml",
            f"unnecessary Cargo manifest change: {path}")
    require(not path.endswith(".bak") and ".bak." not in path,
            f"backup file included: {path}")

print(f"B-MEMORY STATIC INTEGRATION AUDIT PASSED: {len(B1)} B1 + {len(B2)} B2 core files")
