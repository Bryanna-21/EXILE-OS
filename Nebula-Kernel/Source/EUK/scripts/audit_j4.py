#!/usr/bin/env python3
"""J4 manifest, architecture, baseline and protected-path audit."""
from pathlib import Path
import hashlib,json,os,re,subprocess,sys
ROOT=Path(__file__).resolve().parents[1];REPO=ROOT.parents[2];SRC=ROOT/"src/j4"
K2_BRANCH="delivery/euk-k2-final-validation-2026-12-12"
K4_SUCCESSOR_PATHS={".github/workflows/euk-k4-integration.yml",".github/workflows/exile-validation.yml","Nebula-Kernel/Source/EUK/K4_MANIFEST.json","Nebula-Kernel/Source/EUK/docs/K4_HARDWARE_MULTICORE.md","Nebula-Kernel/Source/EUK/scripts/audit_k4.py","Nebula-Kernel/Source/EUK/scripts/test_k4.py","Nebula-Kernel/Source/EUK/src/k4/device_capabilities.rs","Nebula-Kernel/Source/EUK/src/k4/dma_policy.rs","Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S"}
K2_ALLOWED=(".github/workflows/euk-u2.yml","Nebula-Kernel/Source/EUK/scripts/test_u2.py","Nebula-Kernel/Source/EUK/scripts/audit_u3.py",".github/workflows/euk-k2-memory.yml",".github/workflows/euk-k2-runtime.yml",".github/workflows/euk-smp-stress.yml",".github/workflows/euk-h5.yml",".github/workflows/euk-j1.yml",".github/workflows/euk-j2.yml",".github/workflows/euk-j3.yml",".github/workflows/euk-j4.yml",".github/workflows/euk-j5.yml",".github/workflows/euk-i1.yml",".github/workflows/exile-native-kernel-build.yml",".github/workflows/exile-dependency-audit.yml",".github/workflows/exile-lint.yml",".github/workflows/exile-unit-tests.yml",".github/workflows/exile-validation.yml","Nebula-Kernel/Source/EUK/K2_","Nebula-Kernel/Source/EUK/docs/K2_","Nebula-Kernel/Source/EUK/scripts/audit_k2_","Nebula-Kernel/Source/EUK/scripts/test_k2_","Nebula-Kernel/Source/EUK/K2_MEMORY_MANIFEST.json","Nebula-Kernel/Source/EUK/K2_RUNTIME_MANIFEST.json","Nebula-Kernel/Source/EUK/scripts/build.py","Nebula-Kernel/Source/EUK/src/address_space.rs","Nebula-Kernel/Source/EUK/src/apic.rs","Nebula-Kernel/Source/EUK/src/d3_demo.rs","Nebula-Kernel/Source/EUK/src/k2_sched_demo.rs","Nebula-Kernel/Source/EUK/src/u2/boot_adapter.rs","Nebula-Kernel/Source/EUK/src/u3/stack_vm.rs","Nebula-Kernel/Source/EUK/src/u3/tests.rs","Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S",".github/workflows/euk-k4-integration.yml","Nebula-Kernel/Source/EUK/K4_MANIFEST.json","Nebula-Kernel/Source/EUK/docs/K4_HARDWARE_MULTICORE.md","Nebula-Kernel/Source/EUK/scripts/audit_k4.py","Nebula-Kernel/Source/EUK/scripts/test_k4.py","Nebula-Kernel/Source/EUK/J2_MANIFEST.json","Nebula-Kernel/Source/EUK/J3_MANIFEST.json","Nebula-Kernel/Source/EUK/J4_MANIFEST.json","Nebula-Kernel/Source/EUK/J5_MANIFEST.json","Nebula-Kernel/Source/EUK/scripts/audit_j1.py","Nebula-Kernel/Source/EUK/scripts/audit_j2.py","Nebula-Kernel/Source/EUK/scripts/audit_j3.py","Nebula-Kernel/Source/EUK/scripts/audit_j5.py","Nebula-Kernel/Source/EUK/scripts/audit_j4.py")
# The GCC std-module compatibility patch is an intentional K2 toolchain support input.
K2_PREFIXES=("Nebula-Kernel/Source/EUK/docs/K2_","Nebula-Kernel/Source/EUK/scripts/audit_k2_","Nebula-Kernel/Source/EUK/scripts/test_k2_","Nebula-Kernel/Source/EUK/K2_","Toolchain/Patches/gcc/")
K2_CANDIDATE=(os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or subprocess.run(["git","-C",str(REPO),"branch","--show-current"],capture_output=True,text=True).stdout.strip())==K2_BRANCH
BASELINE="6a1c3cd381016ce32fa42a4c6ee10e04f72c9202"
BRANCH="delivery/euk-j4-interrupt-controller-abstraction-2026-12-12"
J5_BRANCH="delivery/euk-j5-firmware-interrupt-topology-2026-12-12"
K1_BRANCH=K2_BRANCH if K2_CANDIDATE else "delivery/euk-k1-integration-audit-2026-12-12"
K3_BRANCH="euk/k3-ci-order-and-audit-followup"
K4_BRANCH="delivery/euk-k4-smp-device-integration-2026-12-12"
K5_BRANCH="delivery/euk-k5-release-readiness-2026-12-12"
CLEANUP_BRANCH="cleanup/remove-remaining-project-docs-2026-12-12"
FINAL_BRANCH="nebula/final-acceptance-retirement-2026-12-20"
J5_BASELINE="b85e58a1e12a423cbedba2cf207f6fbfd13efcb6"
def need(ok,msg):
    if not ok: raise SystemExit("J4 audit failed: "+msg)
def main():
    m=json.loads((ROOT/"J4_MANIFEST.json").read_text(encoding="utf-8"))
    need(m["base_commit"]==BASELINE,"baseline mismatch")
    need(m["target_branch"]==BRANCH,"J4 manifest target-branch mismatch")
    branch=os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or subprocess.run(["git","-C",str(REPO),"branch","--show-current"],capture_output=True,text=True).stdout.strip()
    if branch==K5_BRANCH:
        subprocess.run(["git","-C",str(REPO),"fetch","origin","main"],check=True,capture_output=True,text=True)
    successor=branch in (J5_BRANCH,K1_BRANCH,K3_BRANCH,K4_BRANCH,K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH)
    if branch!=BRANCH and not successor:
        print(f"J4 audit skipped: unrelated branch {branch!r}; J4 successor inventories are not this PR's scope.")
        return
    need(branch==BRANCH or successor,"branch mismatch")
    j5_manifest={}
    if successor or K2_CANDIDATE:
        j5_manifest=json.loads((ROOT/"J5_MANIFEST.json").read_text(encoding="utf-8"))
        need(j5_manifest["baseline_commit"]==J5_BASELINE and j5_manifest["development_branch"]==J5_BRANCH,"J5 successor manifest mismatch")
    k3_manifest={}
    if branch in (K3_BRANCH,K4_BRANCH,K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH):
        k3_manifest=json.loads((ROOT/"K3_MANIFEST.json").read_text(encoding="utf-8"))
        need(k3_manifest["milestone"]=="K3-USER-EXECUTION"
             and k3_manifest["development_branch"]==K3_BRANCH,
             "K3 successor manifest mismatch")
    need(m["new_file_count"]==len(m["new_paths"]),"new-file inventory mismatch")
    need(len(m["rust_modules"])>=20,"fewer than 20 Rust modules")
    need(m["test_count"]>=35,"fewer than 35 declared tests")
    k5_manifest={}
    if branch in (K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH):
        k5_manifest=json.loads((ROOT/"K5_MANIFEST.json").read_text(encoding="utf-8"))
        need(k5_manifest["milestone"]=="K5-REL" and k5_manifest["development_branch"]==K5_BRANCH,
             "K5 successor manifest mismatch")
    k5_modified=set(k5_manifest.get("modified_paths", []))
    if K2_CANDIDATE:
        k3_manifest=json.loads((ROOT/"K3_MANIFEST.json").read_text(encoding="utf-8"))
        need(k3_manifest["milestone"]=="K3-USER-EXECUTION"
             and k3_manifest["development_branch"]==K3_BRANCH,
             "K3 successor manifest mismatch")
    need(not any(p.startswith("Kernel/") for p in m["new_paths"]+m["modified_paths"]),"protected Kernel path listed")
    exclusions={"Nebula-Kernel/Source/EUK/J4_MANIFEST.json","Nebula-Kernel/Source/EUK/scripts/audit_j4.py"}
    need(set(m["installed_files"])==set(m["new_paths"])-exclusions,"installed-file inventory mismatch")
    if K2_CANDIDATE:
        inherited=set(k3_manifest.get("modified_paths",[])) | K4_SUCCESSOR_PATHS
        m["installed_files"]={rel:meta for rel,meta in m["installed_files"].items() if rel not in inherited}
    for rel,meta in m["installed_files"].items():
        if branch in (K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH) and rel==".github/workflows/euk-j4.yml":
            unchanged=subprocess.run(["git","-C",str(REPO),"diff","--quiet","origin/main...HEAD","--",rel],check=False)
            need(unchanged.returncode==0,"K5 changed inherited J4 workflow")
            continue
        if branch in (K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH) and rel in k5_modified:
            continue
        if branch in (K3_BRANCH,K4_BRANCH,K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH) and rel in k3_manifest.get("modified_paths",[]):
            continue
        if branch==FINAL_BRANCH and rel=="Nebula-Kernel/Source/EUK/J3_MANIFEST.json":
            # J3 integrity inventory is refreshed by the final migration audit.
            continue
        if branch==FINAL_BRANCH:
            unchanged=subprocess.run(["git","-C",str(REPO),"diff","--quiet","origin/main...HEAD","--",rel],check=False)
            need(unchanged.returncode==0,"final integration changed inherited J4 installed file "+rel)
            continue
        if successor and rel not in j5_manifest.get("modified_files",{}):
            restore_manifest=os.environ.get("OMNI_RESTORED_DOCS_MANIFEST")
            restored_docs=set(Path(restore_manifest).read_text(encoding="utf-8").splitlines()) if restore_manifest and Path(restore_manifest).is_file() else set()
            if branch in (K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH) and rel in restored_docs:
                p=REPO/rel
                need(p.is_file(),"restored archived file missing "+rel)
                raw=p.read_bytes()
                need(len(raw)==meta["bytes"],"restored archived file size mismatch "+rel)
                need(hashlib.sha256(raw).hexdigest()==meta["sha256"],"restored archived file hash mismatch "+rel)
                continue
            base_blob=subprocess.run(["git","-C",str(REPO),"rev-parse",f"{J5_BASELINE}:{rel}"],check=True,capture_output=True,text=True).stdout.strip()
            head_blob=subprocess.run(["git","-C",str(REPO),"rev-parse",f"HEAD:{rel}"],check=True,capture_output=True,text=True).stdout.strip()
            need(base_blob==head_blob,"successor changed inherited installed file "+rel)
            continue
        if successor:
            meta=j5_manifest.get("modified_files",{}).get(rel,meta)
        p=REPO/rel;need(p.is_file(),"missing "+rel);raw=p.read_bytes();need(len(raw)==meta["bytes"],"size mismatch "+rel);need(hashlib.sha256(raw).hexdigest()==meta["sha256"],"hash mismatch "+rel)
    need(set(m["modified_files"])==set(m["modified_paths"]),"modified-file inventory mismatch")
    if K2_CANDIDATE:
        inherited=set(k3_manifest.get("modified_paths",[])) | K4_SUCCESSOR_PATHS | {"Nebula-Kernel/Source/EUK/scripts/audit_j4.py"}
        m["modified_files"]={rel:meta for rel,meta in m["modified_files"].items() if rel not in inherited}
    for rel,meta in m["modified_files"].items():
        if branch in (K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH) and rel in k5_modified:
            continue
        if branch in (K3_BRANCH,K4_BRANCH,K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH) and rel in k3_manifest.get("modified_paths",[]):
            # K3's source audit owns the newer cfg-gated address-space module binding.
            continue
        if branch==FINAL_BRANCH and rel=="Nebula-Kernel/Source/EUK/J3_MANIFEST.json":
            # J3 integrity inventory is refreshed by the final migration audit.
            continue
        if branch==FINAL_BRANCH:
            unchanged=subprocess.run(["git","-C",str(REPO),"diff","--quiet","origin/main...HEAD","--",rel],check=False)
            need(unchanged.returncode==0,"final integration changed inherited J4 modified file "+rel)
            continue
        if successor and rel not in j5_manifest.get("modified_files",{}):
            base_blob=subprocess.run(["git","-C",str(REPO),"rev-parse",f"{J5_BASELINE}:{rel}"],check=True,capture_output=True,text=True).stdout.strip()
            head_blob=subprocess.run(["git","-C",str(REPO),"rev-parse",f"HEAD:{rel}"],check=True,capture_output=True,text=True).stdout.strip()
            need(base_blob==head_blob,"successor changed inherited modified file "+rel)
            continue
        if successor:
            meta=j5_manifest.get("modified_files",{}).get(rel,meta)
        p=REPO/rel
        need(p.is_file(),"missing modified file "+rel)
        raw=p.read_bytes()
        need(len(raw)==meta["bytes"],"modified-file size mismatch "+rel)
        need(hashlib.sha256(raw).hexdigest()==meta["sha256"],"modified-file hash mismatch "+rel)
    code="\n".join("\n".join(x for x in p.read_text(encoding="utf-8").splitlines() if not x.lstrip().startswith("//")) for p in SRC.glob("*.rs"))
    for pat,label in [(r"\bunsafe\b","unsafe"),(r"asm!|global_asm|core::arch|read_volatile|write_volatile","hardware instruction/access"),(r"\b(outb|outw|outl|inb|inw|inl)\b","port I/O"),(r"irq::dispatch","competing dispatch path")]: need(not re.search(pat,code,re.I),label)
    need(re.search(r"HARDWARE_OPERATIONS_SUPPORTED\s*:\s*bool\s*=\s*false", (SRC/"mod.rs").read_text()) is not None,"hardware boundary absent")
    kernel=(ROOT/"src/kernel.rs").read_text();build=(ROOT/"scripts/build.py").read_text()
    need('#[cfg(euk_j4)]' in kernel and "mod j4;" in kernel and "j4::" not in kernel,"kernel opt-in isolation invalid")
    need("if a.j4: a.j3 = True" in build and "['--cfg','euk_j4'] if a.j4 else []" in build,"build chain invalid")
    try:
        base=subprocess.run(["git","-C",str(REPO),"merge-base","HEAD",BASELINE],check=True,capture_output=True,text=True).stdout.strip();need(base==BASELINE,"baseline is not branch ancestor")
        for rel,blob in m["baseline_blob_shas"].items():
            probe=subprocess.run(["git","-C",str(REPO),"rev-parse",f"{BASELINE}:{rel}"],check=False,capture_output=True,text=True)
            if probe.returncode != 0 and branch == FINAL_BRANCH:
                # Final migration may carry paths introduced after the historical J4 baseline.
                # Their current integrity is checked against origin/main in the successor audit.
                unchanged=subprocess.run(["git","-C",str(REPO),"diff","--quiet","origin/main...HEAD","--",rel],check=False)
                need(unchanged.returncode==0,"final integration changed file absent from historical J4 baseline "+rel)
                continue
            need(probe.returncode==0,"baseline path unavailable: "+rel)
            need(probe.stdout.strip()==blob,"baseline blob mismatch: "+rel)
        branch_now=os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or subprocess.run(["git","-C",str(REPO),"branch","--show-current"],check=True,capture_output=True,text=True).stdout.strip();need(branch_now==branch,"wrong checked-out branch")
        # Keep BASELINE for the milestone's immutable provenance checks, but
        # compare the changed-path allowlist against the current PR target.
        subprocess.run(["git","-C",str(REPO),"fetch","origin","main"],check=True,capture_output=True,text=True)
        changed=subprocess.run(["git","-C",str(REPO),"diff","--name-only","origin/main...HEAD"],check=True,capture_output=True,text=True).stdout.splitlines()
        if K2_CANDIDATE:
            k2_untracked=subprocess.run(["git","-C",str(REPO),"ls-files","--others","--exclude-standard"],check=True,capture_output=True,text=True).stdout.splitlines()
            k2_paths=[p for p in changed+k2_untracked if p in K2_ALLOWED or p.startswith(K2_PREFIXES)]
            j5_manifest["new_paths"]=list(j5_manifest.get("new_paths",[]))+[".github/workflows/euk-k1-audit.yml","Nebula-Kernel/Source/EUK/docs/K1_INTEGRATION_AUDIT.md","Nebula-Kernel/Source/EUK/docs/K1_SUBSYSTEM_MATRIX.json","Nebula-Kernel/Source/EUK/docs/K1_DEPENDENCY_REGISTER.json","Nebula-Kernel/Source/EUK/scripts/audit_k1.py"]+list(k3_manifest.get("new_paths",[]))+list(k3_manifest.get("modified_paths",[]))+list(K4_SUCCESSOR_PATHS)+k2_paths
        untracked=subprocess.run(["git","-C",str(REPO),"ls-files","--others","--exclude-standard"],check=True,capture_output=True,text=True).stdout.splitlines()
        restore_manifest=os.environ.get("OMNI_RESTORED_DOCS_MANIFEST")
        restored_docs=set(Path(restore_manifest).read_text(encoding="utf-8").splitlines()) if restore_manifest and Path(restore_manifest).is_file() else set()
        untracked=[name for name in untracked if name not in restored_docs]
        allowed=tuple(m["new_paths"]+m["modified_paths"]+(j5_manifest.get("new_paths",[])+j5_manifest.get("modified_paths",[]) if successor else [])+(([".github/workflows/guardian-a1.yml","Nebula-Kernel/Source/EUK/GUARDIAN_A1_MANIFEST.json","Nebula-Kernel/Source/EUK/docs/GUARDIAN_A1_DELIVERY_REPORT.md","Nebula-Kernel/Source/EUK/scripts/audit_guardian_a1.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_a1.py","Nebula-Kernel/Source/EUK/src/guardian/"]) if successor else [])+(([".github/workflows/euk-k1-audit.yml","Nebula-Kernel/Source/EUK/docs/K1_INTEGRATION_AUDIT.md","Nebula-Kernel/Source/EUK/docs/K1_SUBSYSTEM_MATRIX.json","Nebula-Kernel/Source/EUK/docs/K1_DEPENDENCY_REGISTER.json","Nebula-Kernel/Source/EUK/scripts/audit_k1.py"]) if branch in (K1_BRANCH,K3_BRANCH,K4_BRANCH,K5_BRANCH,FINAL_BRANCH) else [])+(k3_manifest.get("new_paths",[])+k3_manifest.get("modified_paths",[]) if branch in (K3_BRANCH,K4_BRANCH,K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH) else [])+(([".github/workflows/euk-k4-integration.yml",".github/workflows/exile-validation.yml","Nebula-Kernel/Source/EUK/K4_MANIFEST.json","Nebula-Kernel/Source/EUK/docs/K4_HARDWARE_MULTICORE.md","Nebula-Kernel/Source/EUK/scripts/audit_k4.py","Nebula-Kernel/Source/EUK/scripts/test_k4.py","Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S"]) if branch in (K4_BRANCH,K5_BRANCH,FINAL_BRANCH) else [])+(k5_manifest.get("new_paths",[])+k5_manifest.get("modified_paths",[])+k5_manifest.get("shared_paths",[]) if branch in (K5_BRANCH,CLEANUP_BRANCH,FINAL_BRANCH) else [])+((["README.md",".github/workflows/euk-k2-memory.yml",".github/workflows/euk-k2-runtime.yml","Nebula-Kernel/Source/EUK/K2_MEMORY_MANIFEST.json","Nebula-Kernel/Source/EUK/K2_RUNTIME_MANIFEST.json","Nebula-Kernel/Source/EUK/docs/K2_MEMORY_ACCEPTANCE.md","Nebula-Kernel/Source/EUK/docs/K2_MEMORY_ARCHITECTURE.md","Nebula-Kernel/Source/EUK/docs/K2_MEMORY_FILE_INVENTORY.md","Nebula-Kernel/Source/EUK/docs/K2_RUNTIME_INTEGRATION.md","Nebula-Kernel/Source/EUK/scripts/audit_i1.py","Nebula-Kernel/Source/EUK/scripts/audit_j1.py","Nebula-Kernel/Source/EUK/scripts/audit_j2.py","Nebula-Kernel/Source/EUK/scripts/audit_j3.py","Nebula-Kernel/Source/EUK/scripts/audit_k2_memory.py"]) if branch in (CLEANUP_BRANCH,FINAL_BRANCH) else []))
        allowed=allowed+(".github/workflows/euk-k6-integration.yml",)
        if branch==FINAL_BRANCH:
            allowed=allowed+(".github/workflows/euk-k-service.yml",".github/workflows/euk-k7-certification.yml","Nebula-Kernel/Source/EUK/K_SERVICE_MANIFEST.json","Nebula-Kernel/Source/EUK/scripts/audit_k_service.py","Nebula-Kernel/Source/EUK/scripts/test_k3.py")
            allowed=allowed+tuple(k5_manifest.get("extension_paths",[]))+tuple(k5_manifest.get("validation_scripts",[]))
            allowed=allowed+("Nebula-Kernel/scripts/audit_legacy_retirement.py", "Nebula-Kernel/Source/EUK/J3_MANIFEST.json", ".github/workflows/nebula-consolidation.yml", ".github/workflows/exile-kernel-boot.yml", ".github/workflows/guardian-a5.yml")
        if branch in {"repair/ci-red-k3-omni8-2026-12-22", "repair/ci-red-k3-omni8-validation-2026-12-22"}:
            allowed=allowed+(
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
            )
        for path in changed+untracked:
            legacy_retirement_path = branch == FINAL_BRANCH and path.startswith(("ExileKernel/", "OMNI-Kernel/"))
            need(path in allowed or path.startswith("Nebula-Kernel/Source/EUK/src/guardian/") or legacy_retirement_path,"unauthorized path "+path)
            need(not path.startswith("Kernel/"),"protected path changed")
    except (FileNotFoundError,subprocess.CalledProcessError) as exc:
        detail=getattr(exc,"stderr",None)
        need(False,f"git baseline/branch audit unavailable: {exc}; stderr={detail!r}")
    print("J4 static audit PASS: manifest, source boundaries, baseline ancestry and protected paths verified.")
if __name__=="__main__":main()
