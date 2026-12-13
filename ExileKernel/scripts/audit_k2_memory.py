#!/usr/bin/env python3
"""Source-contract audit for K2-MEM. This is not a substitute for runtime evidence."""
from pathlib import Path
import json

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"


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
    need(manifest["baseline_commit"] == "752d8f53ec035eff73ed1d314deb8c3a8c08e4f9",
         "baseline mismatch")
    for rel in manifest["required_files"]:
        read(ROOT / rel)

    h1 = read(SRC / "frame_alloc.rs")
    h2mod = read(SRC / "h2" / "mod.rs")
    h2own = read(SRC / "h2" / "ownership.rs")
    h3mod = read(SRC / "h3" / "mod.rs")
    h3exec = read(SRC / "h3" / "executor.rs")
    u2txn = read(SRC / "u2" / "mapping_transaction.rs")
    u2verify = read(SRC / "u2" / "verification.rs")
    u2guard = read(SRC / "u2" / "guard_pages.rs")
    u3mod = read(SRC / "u3" / "mod.rs")
    u3vm = read(SRC / "u3" / "stack_vm.rs")
    e3mod = read(SRC / "e3" / "vm" / "mod.rs")
    e3selftest = read(SRC / "e3" / "vm" / "mission_f" / "hw_selftest.rs")
    vmhook = read(SRC / "kernel.rs")
    qemu = read(ROOT / "scripts" / "test_k2_memory_qemu.py")
    e3map = read(SRC / "e3" / "vm" / "map.rs")
    e3protect = read(SRC / "e3" / "vm" / "protect.rs")
    e3unmap = read(SRC / "e3" / "vm" / "unmap.rs")
    e3space = read(SRC / "e3" / "vm" / "space.rs")
    e3h2 = read(SRC / "e3" / "vm" / "h2_frame_source.rs")
    e3tlb = read(SRC / "e3" / "vm" / "tlb.rs")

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

    # E3 owns general 4 KiB mapping/protection/unmapping. These operations are
    # failure-safe but remain inactive-root operations, not live CR3 evidence.
    need("pub mod map;" in e3mod and "pub mod protect;" in e3mod and "pub mod unmap;" in e3mod,
         "E3 VM mapping/protection modules must remain the single implementation owner")
    need("pub fn map_4k(" in e3map, "E3 map_4k implementation absent")
    need("pub fn protect_4k(" in e3protect, "E3 protect_4k implementation absent")
    need("pub fn unmap_4k(" in e3unmap, "E3 unmap_4k implementation absent")
    need("pub fn recover(" in e3space and "pub fn teardown(" in e3space,
         "E3 recovery/teardown lifecycle absent")
    need("Stage::Map4k" in e3selftest and "Stage::Protect" in e3selftest
         and "Stage::Unmap" in e3selftest and "Stage::Teardown" in e3selftest,
         "hardware-backed E3 selftest must exercise map/protect/unmap/teardown")
    need("vm_selftest::run(frames, MAP_LIMIT as u64)" in vmhook,
         "E3 selftest must be wired behind its explicit build cfg")
    need('"--vm-selftest"' in qemu and '"EUK VM STAGE protect ok"' in qemu
         and '"EUK VM STAGE unmap ok"' in qemu and '"EUK VM: CR3 unchanged"' in qemu,
         "K2 QEMU matrix must execute and verify E3 hardware-backed inactive-root operations")
    need("H2Memory" in e3h2 and "FrameLease" in e3h2,
         "E3 H2 lease-backed frame source absent")
    need("Local-CPU invalidation only" in e3tlb,
         "E3 TLB evidence boundary must remain local-CPU only")
    tests = read(ROOT / "scripts" / "test_vm_runtime_backend.py")
    need('("e3", ROOT / "src/e3/mod.rs")' in tests and '"e3::"' in tests,
         "E3 host test harness is not selected for execution")
    need("e3_inactive_vm_qemu" in manifest["validation"],
         "E3 inactive-root QEMU validation status missing")
    inactive_limits = [str(item).strip() for item in manifest.get("limitations", [])]
    need(
        manifest.get("e3_qemu_limit")
        == "hardware-backed inactive page-table root; recording-only TLB; CR3 unchanged; no live activation or SMP shootdown",
        "E3 inactive-root QEMU limit field missing",
    )
    need(any(
        "E3 QEMU acceptance uses a hardware-backed inactive root" in item
        and "recording-only TLB" in item
        and "does not claim CR3 activation or SMP shootdown" in item
        for item in inactive_limits
    ), "E3 inactive-root QEMU limitation missing: " + repr(inactive_limits))
    need(manifest["hardware_operations_claimed"] is False,
         "hardware evidence boundary must remain explicit")
    need("E3 arbitrary mapping/protect/unmap is exercised with host/model backend; it is not live CR3 activation."
         in manifest["limitations"],
         "inactive-root limitation missing")
    need("No process-owned address-space or ring-3 admission." in manifest["limitations"],
         "scope boundary missing")
    print("K2-MEM source-contract audit passed.")


if __name__ == "__main__":
    main()
