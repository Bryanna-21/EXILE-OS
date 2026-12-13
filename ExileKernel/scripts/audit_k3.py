#!/usr/bin/env python3
"""K3 source ownership and activation-boundary audit; not a hardware test."""
from pathlib import Path
import ast
import json

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
DOCS = ROOT / "docs"


def need(ok, message):
    if not ok:
        raise SystemExit("K3 audit FAILED: " + message)


def read(path):
    need(path.is_file(), "missing " + str(path.relative_to(ROOT)))
    return path.read_text(encoding="utf-8")


def main():
    manifest = json.loads(read(ROOT / "K3_MANIFEST.json"))
    need(manifest["milestone"] == "K3-USER-EXECUTION", "wrong milestone")
    need(manifest["status"] == "integration-validation-foundation", "status must not claim runtime")
    need(manifest["runtime_activation"] == "blocked", "K3 runtime must remain gated")
    need(set(manifest["runtime_prerequisites"]) == {"K2-MEM", "K2-TRAP", "K2-SCHED"},
         "K3 prerequisite set changed")
    need(manifest["new_file_count"] == len(manifest["new_paths"]), "new-file count mismatch")

    register = json.loads(read(DOCS / "K1_DEPENDENCY_REGISTER.json"))
    ids = {item["id"] for item in register["milestones"]}
    need({"K2-MEM", "K2-TRAP", "K2-SCHED", "K3-PROC", "K3-ABI"} <= ids,
         "K1 dependency register no longer defines the K2/K3 chain")

    address = read(SRC / "d5" / "address_space.rs")
    process = read(SRC / "d5" / "process.rs")
    elf = read(SRC / "d5" / "elf.rs")
    usermode = read(SRC / "d5" / "usermode.rs")
    g4_image = read(SRC / "g4" / "process_image.rs")
    g4_entry = read(SRC / "g4" / "entry.rs")
    b4_process = read(SRC / "b3" / "process_lifecycle.rs")
    b4_syscall = read(SRC / "b3" / "syscall_dispatch.rs")
    d6_transfer = read(SRC / "d6" / "ipc_transfer.rs")
    g5_route = read(SRC / "g5" / "integration.rs")
    g5_policy = read(SRC / "g5" / "policy.rs")
    kernel = read(SRC / "kernel.rs")
    build = read(ROOT / "scripts" / "build.py")

    need("pub struct AddressSpace" in address and "pub fn destroy" in address,
         "D5 address-space ownership and destroy path missing")
    need("pub unsafe fn activate" in address and "kernel itself is mapped" in address,
         "D5 activation precondition missing")
    need("pub struct ProcessTable" in process and "pub fn collect" in process,
         "D5 process exit/collection lifecycle missing")
    need("pub fn spawn" in g4_image and "pub fn prepare_launch" in g4_entry,
         "G4 process image / first-frame integration missing")
    need("pub fn validate" in elf and "WritableExecutable" in elf,
         "D5 ELF validation/W^X rejection missing")
    need("pub fn build_user_frame" in usermode and "pub fn validate_return_frame" in usermode,
         "D5 user-entry/return validation missing")
    need("pub fn fault_exit" in b4_process and "cleanup_process" in b4_process,
         "B4 process/IPC fault teardown bridge missing")
    need("pub fn handle_frame" in b4_syscall and "validate_return_frame" in b4_syscall,
         "B4 validated syscall frame bridge missing")
    need("stage_transfers" in d6_transfer and "deliver_transfers" in d6_transfer,
         "D6 atomic capability transfer missing")
    need("pub fn route" in g5_route and "deny_all" in g5_policy,
         "G5 syscall policy/route boundary missing")

    # This milestone must not quietly activate an unfinished user path.
    need("#[cfg(euk_d6)]" in kernel and "#[cfg(euk_g4)]" in kernel,
         "existing user execution features lost their explicit gates")
    need('[path = "d5/address_space.rs"]' in kernel and 'mod address_space;' in kernel,
         "D5/G4/G5 builds must bind the page-table-backed D5 address space")
    need(manifest["production_source_modified"] is True
         and set(manifest["modified_paths"]) == {
             "ExileKernel/src/kernel.rs",
             "ExileKernel/scripts/test_b4.py",
             "ExileKernel/scripts/audit_j2.py",
             "ExileKernel/scripts/audit_j1.py",
             "ExileKernel/scripts/audit_j3.py",
             "ExileKernel/scripts/audit_j4.py",
         },
         "module-path source change is not accurately inventoried")
    need(manifest["default_boot_path_changed"] is False
         and manifest["kernel_module_graph_changed"] is True,
         "compile-time module graph change or boot boundary is misreported")
    need("mod k3;" not in kernel and "euk_k3" not in kernel,
         "K3 runtime was wired into kernel.rs before K2 prerequisites")
    need("euk_enter_user" not in kernel and "prepare_launch(" not in kernel,
         "default kernel boot path must not enter user mode")
    need("#[cfg(euk_g5)]" in kernel and "mod g5;" in kernel,
         "G5 security boundary must be included in the explicit opt-in kernel module graph")
    need("if a.g5:" in build and "a.g4 = True" in build and "a.d6 = True" in build,
         "--g5 must compile the G4 process-image and B3/D6 capability/IPC dependencies")
    need("g5::" not in kernel and "euk_enter_user" not in kernel,
         "G5 compilation must not activate syscalls or enter ring 3 from the boot path")

    for rel in ("scripts/test_k3.py", "scripts/audit_k3.py"):
        ast.parse(read(ROOT / rel), filename=rel)

    architecture = read(DOCS / "K3_USER_EXECUTION.md")
    need("integration-validation foundation" in architecture,
         "K3 evidence scope not documented")
    need("A host test or a prepared" in architecture,
         "host-versus-hardware evidence boundary missing")
    print("K3 source ownership and activation-boundary audit passed.")
    print("K3 runtime remains gated; no ring-3/QEMU/hardware claim is made.")


if __name__ == "__main__":
    main()
