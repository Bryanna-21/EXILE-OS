#!/usr/bin/env python3
"""Source-contract audit for K2-MEM. This is not a substitute for runtime evidence."""
from pathlib import Path
import json
import re

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
DOCS = ROOT / "docs"


def need(ok, message):
    if not ok:
        raise SystemExit("K2-MEM audit FAILED: " + message)


def read(path):
    need(path.is_file(), "missing source/evidence: " + str(path.relative_to(ROOT)))
    return path.read_text(encoding="utf-8")


def main():
    manifest = json.loads(read(ROOT / "K2_MEMORY_MANIFEST.json"))
    need(manifest["milestone"] == "K2-MEM", "wrong milestone")
    need(manifest["status"] == "integration-validation", "unexpected manifest status")
    need(manifest["baseline_commit"] == "685c161b6e6794846ac59bd6106eb723679a0235",
         "baseline mismatch")
    for rel in manifest["required_files"]:
        read(ROOT / rel)

    h1 = read(SRC / "frame_alloc.rs")
    h2mod = read(SRC / "h2" / "mod.rs")
    h2own = read(SRC / "h2" / "ownership.rs")
    h3mod = read(SRC / "h3" / "mod.rs")
    h3exec = read(SRC / "h3" / "executor.rs")
    u2mod = read(SRC / "u2" / "mod.rs")
    u2txn = read(SRC / "u2" / "mapping_transaction.rs")
    u2verify = read(SRC / "u2" / "verification.rs")
    u2guard = read(SRC / "u2" / "guard_pages.rs")
    u3mod = read(SRC / "u3" / "mod.rs")
    u3vm = read(SRC / "u3" / "stack_vm.rs")

    need("pub struct FrameAllocator" in h1, "H1 allocator definition absent")
    need("FrameAllocator" in h2own and "allocator:" in h2own,
         "H2 must wrap the sole H1 allocator")
    need("pub struct H2Memory" in h2own and "pub fn release(" in h2own,
         "H2 ownership/release contract absent")
    need("H2Memory" in h2mod, "H2 public ownership surface absent")
    need("H2Memory::release" in h3mod or "memory.release" in h3exec,
         "H3 must release through H2, never H1 directly")
    need("pub struct Txn" in u2txn and "pub fn rollback" in u2txn,
         "U2 transaction rollback contract absent")
    need("verify_kernel_space" in u2verify and "WriteExecute" in u2verify,
         "real-table W^X verification absent")
    need("verify_unmapped" in u2guard and "Error::NotMapped" in u2guard,
         "guard verification must walk actual tables")
    need("StackVm" in u3mod and "unmapped guard" in u3mod,
         "U3 live guarded-stack contract absent")
    need("destroy(" in u3vm and "release" in u3vm,
         "U3 unmap/release lifecycle absent")
    need("Slot::Quarantined { .. } => return Err(Error::Verify)" in u3vm,
         "quarantined stack slots must fail closed during audit")

    acceptance = read(DOCS / "K2_MEMORY_ACCEPTANCE.md")
    architecture = read(DOCS / "K2_MEMORY_ARCHITECTURE.md")
    need("QEMU/TCG is emulator evidence only" in acceptance,
         "hardware evidence boundary missing")
    need("not presented as a general user-process VM API" in architecture,
         "scope boundary missing")
    print("K2-MEM source-contract audit passed.")


if __name__ == "__main__":
    main()
