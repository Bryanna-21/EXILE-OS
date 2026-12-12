#!/usr/bin/env python3
"""K4 dependency and ownership audit; does not claim runtime SMP or driver support."""
from pathlib import Path
import json
import ast

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
DOCS = ROOT / "docs"


def need(ok, message):
    if not ok:
        raise SystemExit("K4 audit FAILED: " + message)


def read(path):
    need(path.is_file(), "missing " + str(path.relative_to(ROOT.parent)))
    return path.read_text(encoding="utf-8")


def main():
    manifest = json.loads(read(ROOT / "K4_MANIFEST.json"))
    need(manifest["milestone"] == "K4-HARDWARE-AND-MULTICORE", "wrong milestone")
    need(manifest["status"] == "architecture-validation-foundation", "runtime completion overclaimed")
    need(manifest["runtime_activation"] == "blocked", "K4 activation must remain gated")
    need(set(manifest["prerequisites"]) == {
        "K2-MEM", "K2-TRAP", "K2-SCHED", "K3-PROC", "K3-ABI"
    }, "K4 prerequisite set changed")
    need(manifest["new_file_count"] == 5, "K4 file count mismatch")
    need(manifest["production_source_modified"] is False, "production source must remain untouched")
    need(manifest["default_boot_path_changed"] is False, "default boot path must remain unchanged")

    register = json.loads(read(DOCS / "K1_DEPENDENCY_REGISTER.json"))
    milestones = {item["id"]: item for item in register["milestones"]}
    need({"K4-SMP", "K4-DEV"} <= set(milestones), "K1 K4 milestones missing")
    need(set(milestones["K4-SMP"]["depends_on"]) == {"K2-SCHED", "K3-PROC"},
         "K4-SMP dependency contract changed")
    need(set(milestones["K4-DEV"]["depends_on"]) == {"K2-TRAP", "K3-ABI"},
         "K4-DEV dependency contract changed")

    kernel = read(SRC / "kernel.rs")
    need("mod smp;" in kernel and "euk_smp" in kernel,
         "existing SMP module/runtime gate missing")
    smp = SRC / "smp"
    for name in ("cpu_local.rs", "startup.rs", "ipi.rs", "shootdown.rs",
                 "ticket_lock.rs", "fpu.rs", "timer.rs"):
        read(smp / name)

    for name in ("i1", "j1", "j2", "j3", "j4"):
        need((SRC / name / "mod.rs").is_file(), "existing device/IRQ owner missing: " + name)

    qemu_workflow = read(ROOT.parent / ".github" / "workflows" / "euk-smp-stress.yml")
    need("1/2/4-vCPU" in qemu_workflow and "scripts/test.py" in qemu_workflow,
         "existing multi-vCPU QEMU regression workflow missing")
    doc = read(DOCS / "K4_HARDWARE_MULTICORE.md")
    for phrase in ("IOMMU", "remote TLB shootdown", "physical-hardware support",
                   "Default boot regression"):
        need(phrase in doc, "required K4 boundary/evidence text missing: " + phrase)

    ast.parse(read(ROOT / "scripts/audit_k4.py"), filename="audit_k4.py")
    ast.parse(read(ROOT / "scripts/test_k4.py"), filename="test_k4.py")
    print("K4 dependency and ownership audit passed.")
    print("K4 runtime remains blocked; no multi-vCPU or physical-hardware pass is claimed.")


if __name__ == "__main__":
    main()
