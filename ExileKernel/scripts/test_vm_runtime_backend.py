#!/usr/bin/env python3
"""Static regression checks for the production Phase 1 VM adapters."""
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
RUNTIME = ROOT / "src" / "runtime"
BACKEND = (RUNTIME / "direct_map_backend.rs").read_text(encoding="utf-8")
SCRUBBER = (RUNTIME / "direct_map_scrubber.rs").read_text(encoding="utf-8")
SMP_ACTIVATION = (RUNTIME / "smp_activation.rs").read_text(encoding="utf-8")
RUNTIME_MOD = (RUNTIME / "mod.rs").read_text(encoding="utf-8")
U2 = (ROOT / "src" / "u2" / "boot_adapter.rs").read_text(encoding="utf-8")
KERNEL = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")


def require(ok: bool, message: str) -> None:
    if not ok:
        raise SystemExit("VM backend test FAILED: " + message)


def position(text: str, needle: str) -> int:
    value = text.find(needle)
    require(value >= 0, "missing source contract: " + needle)
    return value


require("pub struct VerifiedDirectMap" in U2, "U2 direct-map proof type missing")
require("pub direct_map: VerifiedDirectMap" in U2, "U2 activation result must carry the proof")
require(position(U2, "if let Err(e) = result") < position(U2, "let verified_direct_map"),
        "direct-map proof must not escape before post-switch verification")
require("self.map.phys_to_virt(physical, length)" in U2,
        "proof must delegate to the U2 checked coverage map")

require("physical != lease.physical()" in BACKEND,
        "page-table registration must bind physical address to its lease")
require("zero_table_owned" in BACKEND and "OwnershipRequired" in BACKEND,
        "raw page-table registration must be rejected")
require(position(BACKEND, "write_volatile(entries.add(index), 0)") <
        position(BACKEND, "self.registered[slot] = Some(physical)"),
        "table registration must zero before publishing")
require("self.registered_index(table)" in BACKEND,
        "reads and writes must require a registered table")
require(position(BACKEND, "write_volatile(entries.add(index), 0)") <
        position(BACKEND, "self.registered[slot] = None"),
        "table release must scrub before unregistering")
require("self.direct_map.phys_to_virt(physical, PAGE_BYTES)" in BACKEND,
        "table pointers must come from verified U2 translation")
require(re.search(r"physical\s+as\s+\*mut", BACKEND) is None,
        "raw physical-to-pointer cast is forbidden")

E3_BACKEND = (ROOT / "src" / "e3" / "vm" / "backend.rs").read_text(encoding="utf-8")
E3_SPACE = (ROOT / "src" / "e3" / "vm" / "space.rs").read_text(encoding="utf-8")
E3_H2_SOURCE = (ROOT / "src" / "e3" / "vm" / "h2_frame_source.rs").read_text(encoding="utf-8")
require("copy_kernel_half" in E3_BACKEND and "copy_kernel_half(root.physical(), template_root)" in E3_SPACE,
        "E4 roots must inherit only the verified kernel-half template")
E4_TLB = (ROOT / "src" / "e4" / "tlb.rs").read_text(encoding="utf-8")
E4_AS = (ROOT / "src" / "e4" / "address_space.rs").read_text(encoding="utf-8")
require("new_with_callback" in E4_TLB and "self.acknowledge_remote(cpu)" in E4_TLB,
        "remote generation acknowledgements must follow completed shootdown callbacks")
require("smp::shootdown::shootdown" in E4_TLB and "create_with_shootdown" in E4_AS,
        "E4 must be able to use the real C5 cross-CPU invalidation path")
require("page_table_vm_inherits_only_the_supervisor_kernel_half" in E3_H2_SOURCE,
        "E3 must test upper-half inheritance and exclusion of the transitional identity slot")
require("256..512" in BACKEND and "source_root != self.direct_map.kernel_root()" in BACKEND,
        "U2 backend must copy upper-half entries from its verified kernel root only")
require("create_u2_process_address_space_with_shootdown" in (RUNTIME / "vm_runtime.rs").read_text(encoding="utf-8"),
        "production factory must connect the backend and scrubber to E4")
d5_source = (RUNTIME / "d5_frame_source.rs").read_text(encoding="utf-8")
SMP_ACTIVATION = (RUNTIME / "smp_activation.rs").read_text(encoding="utf-8")
require("WrongExecutingCpu" in SMP_ACTIVATION and "executing_cpu" in SMP_ACTIVATION,
        "per-CPU activation must be bound to the currently executing CPU")
require("write_cr3" not in SMP_ACTIVATION and "mov cr3" not in SMP_ACTIVATION,
        "policy layer must not pretend to provide a hardware CR3 loader")
require("D5H2FrameAlloc" in d5_source and "retry_pending_releases" in d5_source,
        "D5 H2 adapter must preserve every lease and provide retryable cleanup")
require("FrameLease" in SCRUBBER and "self.direct_map.phys_to_virt(physical, PAGE_BYTES)" in SCRUBBER,
        "scrubber must translate a live lease through verified U2 coverage")
require("write_volatile" in SCRUBBER and "compiler_fence" in SCRUBBER,
        "scrubber must zero the page with ordered volatile writes")
require(re.search(r"physical\s+as\s+\*mut", SCRUBBER) is None,
        "raw physical-to-pointer cast is forbidden")

require(re.search(r"#\[cfg\(euk_vm_runtime\)\][\s\S]{0,100}mod runtime;", KERNEL) is not None,
        "runtime must remain opt-in")
kernel_code = "\n".join(line.split("//", 1)[0] for line in KERNEL.splitlines())
require(re.search(r"(?<![\w:])runtime::", kernel_code) is None,
        "default boot must not invoke the runtime")

require("pub trait PerCpuRootLoader" in SMP_ACTIVATION,
        "per-CPU root-loader interface missing")
require("WrongExecutingCpu" in SMP_ACTIVATION and "self.loader.executing_cpu()" in SMP_ACTIVATION,
        "per-CPU activation must reject remote root writes")
require("running: [Option<SpaceHandle>; MAX_CPUS]" in SMP_ACTIVATION and
        "loaded: [u64; MAX_CPUS]" in SMP_ACTIVATION,
        "per-CPU running-space and loaded-root state must be independent")
require("failed_load_rolls_back_lifecycle_and_cpu_claim" in SMP_ACTIVATION,
        "failed hardware root loads must roll back activation bookkeeping")
require("deactivation_only_releases_the_executing_cpu" in SMP_ACTIVATION,
        "deactivation must preserve other CPUs running spaces")

require("pub fn audit<S: ActivatableSpace" in SMP_ACTIVATION and "ActivationCountMismatch" in SMP_ACTIVATION,
        "per-CPU audit must reconcile lifecycle activation references with running CPUs")
require("DuplicateRoots" in SMP_ACTIVATION and "RunningRootMismatch" in SMP_ACTIVATION,
        "per-CPU audit must reject duplicate roots and recorded running-root mismatches")
require("audit_tracks_running_references_and_distinct_roots" in SMP_ACTIVATION,
        "per-CPU audit must have host-model regression coverage")

require("On `Err`, it must leave that CPU's current root unchanged" in SMP_ACTIVATION,
        "root-loader failure semantics must preserve the previous CR3")
require("CurrentRootMismatch" in SMP_ACTIVATION and "self.loader.current_root(executing as u8)" in SMP_ACTIVATION,
        "audit must verify the executing CPU's actual root against recorded state")
require("pub mod smp_activation;" in RUNTIME_MOD and "PerCpuActivation" in RUNTIME_MOD,
        "per-CPU activation must be exported by the opt-in runtime")

print("PHASE 1 PRODUCTION VM BACKEND TESTS PASSED")
