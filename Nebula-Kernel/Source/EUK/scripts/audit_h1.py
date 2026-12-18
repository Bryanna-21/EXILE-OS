#!/usr/bin/env python3
"""Static integration audit for EUK H1; no toolchain or hardware required."""
from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
KERNEL = ROOT / "src" / "kernel.rs"
ALLOC = ROOT / "src" / "frame_alloc.rs"
HANDOFF = ROOT / "src" / "phys_handoff.rs"
TESTS = ROOT / "scripts" / "test.py"


def require(condition: bool, message: str) -> None:
    if not condition:
        raise SystemExit(f"H1 audit failed: {message}")


def main() -> int:
    for path in (KERNEL, ALLOC, HANDOFF, TESTS):
        require(path.is_file(), f"missing required file: {path}")

    allocator = ALLOC.read_text(encoding="utf-8")
    handoff = HANDOFF.read_text(encoding="utf-8")
    kernel = KERNEL.read_text(encoding="utf-8")
    tests = TESTS.read_text(encoding="utf-8")

    for symbol in (
        "allocate_aligned", "set_handoff_inventory", "pub fn stats",
        "pub fn release", "pub fn audit", "metadata_capacity_failures",
    ):
        require(symbol in allocator, f"allocator interface missing {symbol}")
    require(not re.search(r"^\s*unsafe\s+(?:fn|impl|extern)|\bunsafe\s*\{", allocator, re.MULTILINE),
            "allocator must not dereference physical memory or use unsafe")
    require("saturating_add" in allocator, "event counters must not wrap")
    require("pub(crate) fn staged_copy" in allocator and "#[derive(Clone)]\npub struct FrameAllocator" not in allocator,
            "allocator state must not be publicly cloneable")
    require("AtomicU64" in allocator and "owner_id" in allocator,
            "allocation tokens must be bound to an allocator instance")
    require("handoff_with_map" in handoff, "normalized-map handoff missing")
    require("Kind::Reserved" in handoff and "Kind::Unusable" in handoff,
            "reserved/unusable map classifications missing")
    require("MetadataCapacity" in handoff, "metadata-capacity handoff failure not surfaced")
    require("phys_handoff::handoff_with_map" in kernel,
            "kernel boot tail does not call normalized-map handoff")
    require("normalized: Option<&[memmap_norm::Interval]>" in kernel,
            "shared boot tail does not accept an existing normalized map")
    require("Some(boot.normalized)" in kernel and "None, info as u64" in kernel,
            "UEFI and Multiboot normalized-map sources are not both wired")
    require("mod frame_alloc;" in kernel and "mod phys_handoff;" in kernel,
            "allocator modules are not registered")
    require('frame_alloc.rs' in tests and '"phys_handoff"' in tests,
            "existing A2 host test group no longer compiles allocator and handoff")
    require("audit_h1.py" in tests, "H1 static audit is not in the repository test harness")

    print("H1 STATIC INTEGRATION AUDIT PASSED")
    return 0


if __name__ == "__main__":
    sys.exit(main())
