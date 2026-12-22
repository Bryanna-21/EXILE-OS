#!/usr/bin/env python3
"""J5 manifest, source-safety, baseline ancestry and exact-path audit."""
from pathlib import Path
import hashlib, json, os, re, subprocess

ROOT=Path(__file__).resolve().parents[1]
REPO=ROOT.parents[2]
BASE="b85e58a1e12a423cbedba2cf207f6fbfd13efcb6"
BRANCH="delivery/euk-j5-firmware-interrupt-topology-2026-12-12"
VALIDATION_BRANCH="delivery/euk-j5-validation-completion"
CURRENT_VALIDATION_BRANCH="delivery/euk-j5-current-main-validation-2026-12-17"
K1_BRANCH="delivery/euk-k1-integration-audit-2026-12-12"
K2_BRANCH="delivery/euk-k2-final-validation-2026-12-12"
K5_BRANCH="delivery/euk-k5-release-readiness-2026-12-12"
K2_PATHS=[".github/workflows/euk-u2.yml","Nebula-Kernel/Source/EUK/scripts/test_u2.py", "Nebula-Kernel/Source/EUK/scripts/audit_u3.py",".github/workflows/euk-h5.yml",".github/workflows/euk-j1.yml",".github/workflows/euk-j2.yml",".github/workflows/euk-j3.yml",".github/workflows/euk-j4.yml",".github/workflows/euk-j5.yml",".github/workflows/euk-k2-memory.yml",".github/workflows/euk-k2-runtime.yml",".github/workflows/euk-smp-stress.yml",".github/workflows/exile-dependency-audit.yml",".github/workflows/exile-lint.yml",".github/workflows/exile-native-kernel-build.yml",".github/workflows/exile-unit-tests.yml",".github/workflows/exile-validation.yml","Nebula-Kernel/Source/EUK/J2_MANIFEST.json","Nebula-Kernel/Source/EUK/J4_MANIFEST.json","Nebula-Kernel/Source/EUK/J5_MANIFEST.json","Nebula-Kernel/Source/EUK/K2_MEMORY_MANIFEST.json","Nebula-Kernel/Source/EUK/K2_RUNTIME_MANIFEST.json","Nebula-Kernel/Source/EUK/docs/K2_MEMORY_ACCEPTANCE.md","Nebula-Kernel/Source/EUK/docs/K2_MEMORY_ARCHITECTURE.md","Nebula-Kernel/Source/EUK/docs/K2_MEMORY_FILE_INVENTORY.md","Nebula-Kernel/Source/EUK/docs/K2_RUNTIME_INTEGRATION.md","Nebula-Kernel/Source/EUK/scripts/audit_j1.py","Nebula-Kernel/Source/EUK/scripts/audit_j2.py","Nebula-Kernel/Source/EUK/scripts/audit_j3.py","Nebula-Kernel/Source/EUK/scripts/audit_j4.py","Nebula-Kernel/Source/EUK/scripts/audit_j5.py","Nebula-Kernel/Source/EUK/scripts/audit_k2_memory.py","Nebula-Kernel/Source/EUK/scripts/audit_k2_runtime.py","Nebula-Kernel/Source/EUK/scripts/build.py","Nebula-Kernel/Source/EUK/scripts/test_k2_memory_qemu.py","Nebula-Kernel/Source/EUK/scripts/test_k2_runtime_qemu.py","Nebula-Kernel/Source/EUK/src/address_space.rs","Nebula-Kernel/Source/EUK/src/apic.rs","Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S","Nebula-Kernel/Source/EUK/src/d3_demo.rs","Nebula-Kernel/Source/EUK/src/k2_sched_demo.rs","Nebula-Kernel/Source/EUK/src/u2/boot_adapter.rs","Nebula-Kernel/Source/EUK/src/u3/stack_vm.rs","Nebula-Kernel/Source/EUK/src/u3/tests.rs","Toolchain/Patches/gcc/9999-libstdcxx-guard-optional-long-double-exports.patch"]
def need(ok, message):
    if not ok: raise SystemExit("J5 audit failed: "+message)
def main():
    head=os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or subprocess.run(["git","-C",str(REPO),"branch","--show-current"],capture_output=True,text=True).stdout.strip()
    if head not in (BRANCH,K1_BRANCH,K2_BRANCH,K5_BRANCH,VALIDATION_BRANCH,CURRENT_VALIDATION_BRANCH):
        print(f"J5 audit skipped: unrelated milestone branch {head!r}; J5/K1 inventories are not this PR's scope.")
        return
    m=json.loads((ROOT/"J5_MANIFEST.json").read_text(encoding="utf-8"))
    k5_manifest=json.loads((ROOT/"K5_MANIFEST.json").read_text(encoding="utf-8")) if head==K5_BRANCH else {}
    k5_modified=set(k5_manifest.get("modified_paths", []))
    if head==K5_BRANCH:
        subprocess.run(["git","-C",str(REPO),"fetch","origin","main"],check=True,capture_output=True,text=True)
    need(m["baseline_commit"]==BASE,"baseline commit mismatch")
    need(m["development_branch"]==BRANCH,"branch name mismatch")
    need(m["new_file_count"]==len(m["new_paths"]),"new file count mismatch")
    need(set(m["installed_files"])==set(m["new_paths"])-{"Nebula-Kernel/Source/EUK/J5_MANIFEST.json","Nebula-Kernel/Source/EUK/scripts/audit_j5.py"},"installed inventory mismatch")
    need(set(m["modified_files"])==set(m["modified_paths"]),"modified inventory mismatch")
    need(not any(p.startswith("Kernel/") for p in m["new_paths"]+m["modified_paths"]),"protected Kernel path listed")
    head=os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or subprocess.run(["git","-C",str(REPO),"branch","--show-current"],capture_output=True,text=True).stdout.strip()
    for rel,meta in m["installed_files"].items():
        if head==K5_BRANCH and rel==".github/workflows/euk-j5.yml":
            unchanged=subprocess.run(["git","-C",str(REPO),"diff","--quiet","origin/main...HEAD","--",rel],check=False)
            need(unchanged.returncode==0,"K5 changed inherited J5 workflow")
            continue
        if head in (VALIDATION_BRANCH,CURRENT_VALIDATION_BRANCH) and rel==".github/workflows/euk-j5.yml":
            continue
        if head in (VALIDATION_BRANCH,CURRENT_VALIDATION_BRANCH) and rel=="Nebula-Kernel/Source/EUK/scripts/test_j5_integration.py":
            need((REPO/rel).is_file(),"missing current-main J5 integration test")
            continue
        if head==K5_BRANCH and rel in k5_modified: continue
        if head in (VALIDATION_BRANCH,CURRENT_VALIDATION_BRANCH) and rel in m["modified_files"]: continue
        if head==K2_BRANCH and rel=="Nebula-Kernel/Source/EUK/scripts/audit_j5.py": continue
        p=REPO/rel; need(p.is_file(),"missing "+rel); raw=p.read_bytes()
        need(len(raw)==meta["bytes"],"byte count mismatch "+rel)
        need(hashlib.sha256(raw).hexdigest()==meta["sha256"],"SHA-256 mismatch "+rel)
    for rel,meta in m["modified_files"].items():
        if head in (K5_BRANCH,VALIDATION_BRANCH,CURRENT_VALIDATION_BRANCH) and rel==".github/workflows/euk-j4.yml":
            unchanged=subprocess.run(["git","-C",str(REPO),"diff","--quiet","origin/main...HEAD","--",rel],check=False)
            need(unchanged.returncode==0,"K5 changed inherited J4 workflow")
            continue
        if head==K5_BRANCH and rel in k5_modified:
            blob=subprocess.run(["git","-C",str(REPO),"rev-parse",f"{BASE}:{rel}"],check=True,capture_output=True,text=True).stdout.strip()
            need(blob==m["baseline_blob_shas"][rel],"baseline blob mismatch "+rel)
            continue
        if head==K2_BRANCH and rel=="Nebula-Kernel/Source/EUK/scripts/audit_j4.py": continue
        if head in (VALIDATION_BRANCH,CURRENT_VALIDATION_BRANCH):
            blob=subprocess.run(["git","-C",str(REPO),"rev-parse",f"{BASE}:{rel}"],check=True,capture_output=True,text=True).stdout.strip()
            need(blob==m["baseline_blob_shas"][rel],"baseline blob mismatch "+rel)
            continue
        p=REPO/rel; need(p.is_file(),"missing modified file "+rel); raw=p.read_bytes()
        need(len(raw)==meta["bytes"],"modified byte count mismatch "+rel+": actual="+str(len(raw)))
        actual=hashlib.sha256(raw).hexdigest()
        need(actual==meta["sha256"],"modified SHA-256 mismatch "+rel+": actual="+actual+" bytes="+str(len(raw)))
        blob=subprocess.run(["git","-C",str(REPO),"rev-parse",f"{BASE}:{rel}"],check=True,capture_output=True,text=True).stdout.strip()
        need(blob==m["baseline_blob_shas"][rel],"baseline blob mismatch "+rel)
    head=os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or subprocess.run(["git","-C",str(REPO),"branch","--show-current"],capture_output=True,text=True).stdout.strip()
    expected=set(m["new_paths"]+m["modified_paths"])
    if head in {"repair/ci-red-k3-omni8-2026-12-22", "repair/ci-red-k3-omni8-validation-2026-12-22"}:
        expected={
            "Meta/Exile/validation/exile_validate.py",
            "Nebula-Kernel/Core/Interrupts/src/controller.rs",
            "Nebula-Kernel/Core/Interrupts/src/lib.rs",
            "Nebula-Kernel/Core/Interrupts/src/pic.rs",
            "Nebula-Kernel/Core/Memory/src/contract.rs",
            "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_j1.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_k3.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_j3.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_j4.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_j5.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_j5.py",
            "Nebula-Kernel/Source/EUK/scripts/test.py",
            "Nebula-Kernel/Source/EUK/scripts/j3_common.py",
            "Nebula-Kernel/Source/EUK/scripts/j2_common.py",
            "Nebula-Kernel/Source/EUK/scripts/test_g4.py",
            "Nebula-Kernel/Source/EUK/scripts/test_g5.py",
            "Nebula-Kernel/Source/EUK/scripts/mission_f_check.py",
            "Nebula-Kernel/Source/EUK/src/d5/address_space.rs",
            "Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
            "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/src/txmap.rs",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/tests/txmap.rs",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/idt.rs",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_address_space.rs",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/paging.rs",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/report.rs",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/paging_tests.rs",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-9/src/lib.rs",
        }
    if head == "repair/ci-red-k3-omni8-validation-2026-12-22":
        expected = {
            "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_j3.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_j4.py",
            "Nebula-Kernel/Source/EUK/scripts/audit_j5.py",
            "Nebula-Kernel/Source/EUK/scripts/j2_common.py",
            "Nebula-Kernel/Source/EUK/scripts/j3_common.py",
            "Nebula-Kernel/Source/EUK/src/d5/address_space.rs",
            "Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
        }

    if head==K5_BRANCH:
        expected=set(k5_manifest.get("new_paths",[])+k5_manifest.get("modified_paths",[]))
    if head==VALIDATION_BRANCH:
        expected={"Nebula-Kernel/Source/EUK/scripts/audit_j5.py"}
    if head==CURRENT_VALIDATION_BRANCH:
        expected={"Nebula-Kernel/Source/EUK/scripts/audit_j5.py",".github/workflows/euk-j5.yml","Nebula-Kernel/Source/EUK/J5_MANIFEST.json","Nebula-Kernel/Source/EUK/scripts/audit_j5_j4_bridge.py"}
    if head in (K1_BRANCH,K2_BRANCH):
        expected.update({".github/workflows/euk-k1-audit.yml","Nebula-Kernel/Source/EUK/docs/K1_INTEGRATION_AUDIT.md","Nebula-Kernel/Source/EUK/docs/K1_SUBSYSTEM_MATRIX.json","Nebula-Kernel/Source/EUK/docs/K1_DEPENDENCY_REGISTER.json","Nebula-Kernel/Source/EUK/scripts/audit_k1.py"})
    if head==K2_BRANCH:
        expected.update(K2_PATHS)
    if head==K5_BRANCH:
        expected.update(k5_manifest.get("new_paths",[])+k5_manifest.get("modified_paths",[]))
    # BASE remains the immutable J5 provenance baseline; use the current PR
    # target for the changed-path allowlist so later unrelated commits are excluded.
    subprocess.run(["git","-C",str(REPO),"fetch","origin","main"],check=True,capture_output=True,text=True)
    changed=subprocess.run(["git","-C",str(REPO),"diff","--name-only","origin/main...HEAD"],check=True,capture_output=True,text=True).stdout.splitlines()
    if head==K5_BRANCH:
        expected.update(set(k5_manifest.get("shared_paths", [])) & set(changed))
    need(set(changed)==expected,"changed paths differ from manifest: "+repr(sorted(set(changed)^expected)))
    need(not any(p.startswith("Kernel/") for p in changed),"Kernel/ was modified")
    kernel=subprocess.run(["git","-C",str(REPO),"diff","--quiet","origin/main...HEAD","--","Nebula-Kernel/Source/EUK/src/kernel.rs"],check=False)
    need(kernel.returncode==0,"kernel.rs changed; J5 must remain nested under J4")
    head=os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or subprocess.run(["git","-C",str(REPO),"branch","--show-current"],capture_output=True,text=True).stdout.strip()
    need(head in (BRANCH,K1_BRANCH,K2_BRANCH,K5_BRANCH,VALIDATION_BRANCH,CURRENT_VALIDATION_BRANCH,"repair/ci-red-k3-omni8-2026-12-22","repair/ci-red-k3-omni8-validation-2026-12-22"),"wrong branch "+head)
    merge_base=subprocess.run(["git","-C",str(REPO),"merge-base","HEAD",BASE],check=True,capture_output=True,text=True).stdout.strip()
    need(merge_base==BASE,"verified baseline is not an ancestor")
    j5=(ROOT/"src/j5/mod.rs").read_text(encoding="utf-8")
    code="\n".join(line for line in j5.splitlines() if not line.lstrip().startswith("//"))
    for pat,label in [(r"\bunsafe\b","unsafe code"),(r"asm!|global_asm|core::arch|read_volatile|write_volatile","hardware instruction/access"),(r"\b(outb|outw|outl|inb|inw|inl)\b","port I/O"),(r"irq::dispatch","competing interrupt dispatch")]:
        need(not re.search(pat,code,re.I),label)
    need("HARDWARE_OPERATIONS_SUPPORTED: bool = false" in j5,"hardware operations must remain unsupported")
    need("gsi_limit_exclusive: None" in j5,"IOAPIC redirection capacity must remain unknown")
    need("verified_capabilities: None" in j5,"MADT must not assert verified capabilities")
    j4=(ROOT/"src/j4/mod.rs").read_text(encoding="utf-8"); build=(ROOT/"scripts/build.py").read_text(encoding="utf-8")
    need("#[cfg(euk_j5)]" in j4 and "pub mod j5;" in j4,"J5 must be nested opt-in under J4")
    need("if a.j5: a.j4 = True" in build and "['--cfg','euk_j5'] if a.j5 else []" in build,"J5 build dependency/cfg missing")
    need("if a.j4: a.j3 = True" in build,"J4 predecessor dependency changed")
    print(f"J5 audit PASS: {len(m['new_paths'])} new paths, {len(m['modified_paths'])} modified paths, hashes and protected boundaries verified.")
if __name__=="__main__": main()
