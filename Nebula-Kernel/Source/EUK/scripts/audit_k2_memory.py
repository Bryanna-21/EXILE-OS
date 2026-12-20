#!/usr/bin/env python3
"""Source-contract audit for K2-MEM. This is not a substitute for runtime evidence."""
from pathlib import Path
import json
import os
import subprocess

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"


def need(ok, message):
    if not ok:
        raise SystemExit("K2-MEM audit FAILED: " + message)


def read(path):
    need(path.is_file(), "missing source/evidence: " + str(path.relative_to(ROOT)))
    return path.read_text(encoding="utf-8")


def pr_base_sha():
    """Use the immutable PR event base even if main advances before a queued job starts."""
    event_path = os.environ.get("GITHUB_EVENT_PATH")
    if event_path:
        try:
            event = json.loads(Path(event_path).read_text(encoding="utf-8"))
            base = event.get("pull_request", {}).get("base", {}).get("sha")
            if isinstance(base, str) and base:
                return base
        except (OSError, json.JSONDecodeError):
            pass
    return subprocess.check_output(
        ["git", "merge-base", "HEAD", "origin/main"], cwd=ROOT.parents[2], text=True
    ).strip()


def main():
    manifest = json.loads(read(ROOT / "K2_MEMORY_MANIFEST.json"))
    need(manifest["milestone"] == "K2-MEM", "wrong milestone")
    need(manifest["status"] in {"active-root-QEMU-validation-pending", "active-root-QEMU-passed-pc-q35; full-K2-lifecycle-pending", "full-K2-QEMU-lifecycle-passed-pc-q35; physical-hardware-not-accepted"}, "unexpected manifest status")
    main_baseline = pr_base_sha()
    # K2's manifest records the historical baseline on which the milestone was built.
    # Downstream delivery PRs preserve that provenance; they must not rewrite it to each PR's base.
    baseline_to_base = subprocess.run(
        ["git", "merge-base", "--is-ancestor", manifest["baseline_commit"], main_baseline],
        cwd=ROOT.parents[2], check=False,
    )
    baseline_to_head = subprocess.run(
        ["git", "merge-base", "--is-ancestor", manifest["baseline_commit"], "HEAD"],
        cwd=ROOT.parents[2], check=False,
    )
    need(
        baseline_to_base.returncode == 0 and baseline_to_head.returncode == 0,
        "historical K2 baseline must remain an ancestor of the immutable PR base and candidate",
    )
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
    e3audit = read(SRC / "e3" / "vm" / "audit.rs")
    e3runtime = read(SRC / "vm_selftest.rs")
    u2cr3 = read(SRC / "u2" / "cr3.rs")
    u2adapter = read(SRC / "u2" / "boot_adapter.rs")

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

    # E3 owns general 4 KiB mapping/protection/unmapping. The original fault sweep
    # remains inactive-root; the separate high-half probe proves one live CR3 mapping.
    need("pub mod map;" in e3mod and "pub mod protect;" in e3mod and "pub mod unmap;" in e3mod,
         "E3 VM mapping/protection modules must remain the single implementation owner")
    need("pub fn map_4k(" in e3map, "E3 map_4k implementation absent")
    need("pub fn protect_4k(" in e3protect, "E3 protect_4k implementation absent")
    need("pub fn unmap_4k(" in e3unmap, "E3 unmap_4k implementation absent")
    need("pub fn recover(" in e3space and "pub fn teardown(" in e3space,
         "E3 recovery/teardown lifecycle absent")
    need("KernelRootTemplate" in e3space and "install_kernel_template" in e3space,
         "E3 cannot install a verified shared kernel root template")
    need("root_loaded" in e3space and "RootActive" in e3space
         and "mark_root_unloaded" in e3space,
         "E3 teardown must refuse to reclaim a root until CR3 is restored")
    need("kernel_template_source" in e3audit and "shared_root_entries" in e3audit,
         "E3 audit does not account for borrowed shared kernel/identity tables")
    need("#[cfg(euk_high_half)]\npub fn run_active" in e3runtime
         and "port.write(vm.root_physical())" in e3runtime
         and "port.write(kernel_root)" in e3runtime
         and "active E3 CR3 map/unmap" in e3runtime,
         "E3 live CR3 mapping/restore self-test is missing")
    need("run_active(&mut adapter, outcome.root" in vmhook,
         "active E3 test is not ordered after U2 high-half activation")
    need("h2_memory_mut" in u2adapter and "pub trait Cr3Port" in u2cr3
         and "unsafe fn write" in u2cr3 and "validate_root" in u2cr3,
         "hardware activation must reuse the existing H2 owner and validated U2 CR3 port")
    need("Stage::Map4k" in e3selftest and "Stage::Protect" in e3selftest
         and "Stage::Unmap" in e3selftest and "Stage::Teardown" in e3selftest,
         "hardware-backed E3 selftest must exercise map/protect/unmap/teardown")
    need("vm_selftest::run(frames, MAP_LIMIT as u64)" in vmhook,
         "E3 selftest must be wired behind its explicit build cfg")
    need('"--vm-selftest"' in qemu and '"EUK VM STAGE protect ok"' in qemu
         and '"EUK VM STAGE unmap ok"' in qemu and '"EUK VM: CR3 unchanged"' in qemu,
         "K2 QEMU matrix must retain E3 inactive-root rollback and protection coverage")
    need('"--high-half", "--vm-selftest"' in qemu
         and '"EUK VM: active E3 CR3 map/unmap OK"' in qemu
         and 'for machine in ("pc", "q35")' in qemu,
         "K2 QEMU matrix must activate and tear down E3 roots on pc and q35")
    need("H2Memory" in e3h2 and "FrameLease" in e3h2,
         "E3 H2 lease-backed frame source absent")
    need("Local-CPU invalidation only" in e3tlb,
         "E3 TLB evidence boundary must remain local-CPU only")
    tests = read(ROOT / "scripts" / "test_vm_runtime_backend.py")
    need('("e3", ROOT / "src/e3/mod.rs")' in tests and '"e3::"' in tests,
         "E3 host test harness is not selected for execution")
    need("e3_inactive_vm_qemu" in manifest["validation"],
         "E3 inactive-root QEMU validation status missing")
    limits = [str(item).strip() for item in manifest.get("limitations", [])]
    need(
        manifest.get("e3_qemu_limit")
        == "QEMU pc/q35; E3 root shares verified U2 supervisor identity/kernel mappings; real CR3 load/restore; local INVLPG; BSP-only; no SMP shootdown or physical-hardware claim",
        "E3 active-root QEMU evidence boundary missing",
    )
    need(any(
        "Active E3 QEMU acceptance is BSP-only" in item
        and "no SMP shootdown" in item
        for item in limits
    ), "E3 BSP-only QEMU limitation missing: " + repr(limits))
    need(manifest["hardware_operations_claimed"] is False,
         "hardware evidence boundary must remain explicit")
    need("No process-owned address-space or ring-3 admission." in manifest["limitations"],
         "scope boundary missing")
    print("K2-MEM source-contract audit passed.")


if __name__ == "__main__":
    main()
