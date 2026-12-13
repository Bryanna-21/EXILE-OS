#!/usr/bin/env python3
"""Static integration audit for the opt-in Phase 1 VM runtime boundary."""
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
RUNTIME = ROOT / "src" / "runtime"
REQUIRED = (
    "mod.rs",
    "address_space_activation.rs",
    "frame_ownership.rs",
    "vm_runtime.rs",
    "direct_map_backend.rs",
    "direct_map_scrubber.rs",
    "d5_frame_source.rs",
    "smp_activation.rs",
)

def require(condition: bool, message: str) -> None:
    if not condition:
        raise SystemExit("VM runtime audit failed: " + message)

for name in REQUIRED:
    path = RUNTIME / name
    require(path.is_file() and path.stat().st_size > 500,
            f"missing or suspiciously small runtime module: {name}")

kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
activation = (RUNTIME / "address_space_activation.rs").read_text(encoding="utf-8")
ownership = (RUNTIME / "frame_ownership.rs").read_text(encoding="utf-8")
factory = (RUNTIME / "vm_runtime.rs").read_text(encoding="utf-8")
backend = (RUNTIME / "direct_map_backend.rs").read_text(encoding="utf-8")
scrubber = (RUNTIME / "direct_map_scrubber.rs").read_text(encoding="utf-8")
u2_adapter = (ROOT / "src" / "u2" / "boot_adapter.rs").read_text(encoding="utf-8")
runtime_mod = (RUNTIME / "mod.rs").read_text(encoding="utf-8")
d5_frames = (RUNTIME / "d5_frame_source.rs").read_text(encoding="utf-8")
smp_activation = (RUNTIME / "smp_activation.rs").read_text(encoding="utf-8")

require(
    re.search(r"#\[cfg\(euk_vm_runtime\)\]\s*#\[allow\(dead_code\)\]\s*mod runtime;", kernel)
    is not None,
    "runtime must be declared only under euk_vm_runtime",
)
require("a.vm_runtime and not a.high_half" in build,
        "--vm-runtime must require the U2 high-half prerequisite")
require("['--cfg','euk_vm_runtime'] if a.vm_runtime else []" in build,
        "build.py must emit the runtime cfg")
require("pub fn require_local_cpu" not in activation and "self.require_local_cpu(cpu)?;" in activation,
        "activation entry points must enforce the single-loader CPU boundary")
require("validate_root(fallback_root, physical_limit)" in activation,
        "fallback root must be validated before manager construction")
require("FrameOwner::Process(process_id)" in ownership,
        "process frames must be labelled by the H2 process owner")
d5_source = (RUNTIME / "d5_frame_source.rs").read_text(encoding="utf-8")
require("H2FrameSource" in d5_source and "FrameOwner::Process(process_id)" in d5_source,
        "D5 process-frame adapter must retain H2-owned leases")
require("retry_pending_releases" in d5_source and "self.leases[slot] = Some(lease)" in d5_source,
        "D5 adapter must retain failed or unissued H2 leases for retry")
smp_activation = (RUNTIME / "smp_activation.rs").read_text(encoding="utf-8")
require("executing_cpu" in smp_activation and "WrongExecutingCpu" in smp_activation,
        "per-CPU activation policy must reject attempts to load another CPU's root")
require("load_root(cpu, root)" in smp_activation and "current_root(cpu)" in smp_activation,
        "per-CPU activation must verify the executing CPU's root transition")
require("write_cr3" not in smp_activation and "mov cr3" not in smp_activation,
        "per-CPU activation policy must not embed an unverified CR3 implementation")
require("self.inner.memory().audit()" in ownership,
        "process frame source must expose H2 audit validation")
require("H2Memory" in factory and "AddressSpace::create(" in factory,
        "factory must compose H2 ownership with the existing E4 constructor")
require("create_u2_process_address_space" in factory and "create_u2_process_address_space_with_shootdown" in factory and "U2DirectMapBackend" in factory and "U2DirectMapScrubber" in factory,
        "production factory must wire the verified U2 backend and scrubber into E4")
e3_backend = (ROOT / "src" / "e3" / "vm" / "backend.rs").read_text(encoding="utf-8")
e3_space = (ROOT / "src" / "e3" / "vm" / "space.rs").read_text(encoding="utf-8")
require("copy_kernel_half" in e3_backend and "copy_kernel_half(root.physical(), template_root)" in e3_space,
        "E3 must install the verified shared kernel-half during root creation")
require("kernel_template_root" in e3_space and "with_kernel_template_root" in e3_space,
        "E3 VM configuration must carry an optional verified kernel template")
require("kernel_root: new_root" in u2_adapter and "pub const fn kernel_root" in u2_adapter,
        "U2 proof must bind the shared template to the activated root")
require("does not load CR3 or activate the new address space" in factory,
        "production factory must remain construction-only")
tlb = (ROOT / "src" / "e4" / "tlb.rs").read_text(encoding="utf-8")
address_space = (ROOT / "src" / "e4" / "address_space.rs").read_text(encoding="utf-8")
require("new_with_callback" in tlb and "self.acknowledge_remote(cpu)" in tlb,
        "TLB generations must clear remote-pending bits only after synchronous shootdown success")
require("c5_shootdown_callback" in tlb and "smp::shootdown::shootdown" in tlb,
        "E4 must provide the real C5 IPI shootdown adapter")
require("create_with_shootdown" in address_space and "TrackedTlb::new_with_callback" in address_space,
        "E4 address-space construction must support the C5 callback")
require("VerifiedDirectMap" in u2_adapter and "direct_map: verified_direct_map" in u2_adapter,
        "U2 must return its verified direct-map proof only after successful activation")
require("zero_table_owned" in backend and "lease.physical()" in backend,
        "page-table backend must require a matching live ownership lease")
require("self.direct_map.phys_to_virt(physical, PAGE_BYTES)" in backend,
        "page-table access must use U2-verified physical coverage")
require("release_table_checked" in backend and "write_volatile" in backend,
        "table release must scrub and unregister the page before frame release")
require("FrameLease" in scrubber and "self.direct_map.phys_to_virt(physical, PAGE_BYTES)" in scrubber,
        "data-frame scrubber must translate the leased page through verified U2 coverage")
require("write_volatile" in scrubber and "compiler_fence" in scrubber,
        "data-frame scrubber must zero all words with ordered volatile writes")
require("pub mod direct_map_backend;" in runtime_mod and "pub mod direct_map_scrubber;" in runtime_mod,
        "runtime module must export the production backend and scrubber")
require("D5H2FrameAlloc" in runtime_mod and "pub mod d5_frame_source;" in runtime_mod,
        "runtime module must export the H2-backed D5 frame adapter")
require("H2FrameSource" in d5_frames and "FrameOwner::Process(process_id)" in d5_frames,
        "D5 frame allocations must be owned by the process through H2")
require("[Option<FrameLease>; SLOTS]" in d5_frames and "self.source.release(lease)" in d5_frames,
        "D5 address-only frees must resolve to retained generation-checked leases")
require("self.source.audit()" in d5_frames,
        "D5 adapter must expose the H2 ownership audit")
require("FrameAllocator::new" not in d5_frames.split("#[cfg(test)]", 1)[0],
        "D5 adapter must not create a second physical allocator")
require("PerCpuRootLoader" in smp_activation and "executing_cpu" in smp_activation,
        "SMP activation must use an executing-CPU-aware root-loader contract")
require("WrongExecutingCpu" in smp_activation and "self.loader.load_root(cpu, root)" in smp_activation,
        "SMP activation must refuse remote CR3 writes and load only the local CPU root")
require("running: [Option<SpaceHandle>; MAX_CPUS]" in smp_activation and "loaded: [u64; MAX_CPUS]" in smp_activation,
        "SMP activation must track running spaces and loaded roots independently per CPU")

require("pub fn audit<S: ActivatableSpace" in smp_activation and "ActivationCountMismatch" in smp_activation,
        "SMP bookkeeping audit must reconcile lifecycle activation references")
require("DuplicateRoots" in smp_activation and "RunningRootMismatch" in smp_activation,
        "SMP audit must detect duplicate roots and running-root bookkeeping drift")

require("On `Err`, it must leave that CPU's current root unchanged" in smp_activation,
        "per-CPU loader must define failure-atomic root-load semantics")
require("CurrentRootMismatch" in smp_activation and "self.loader.current_root(executing as u8)" in smp_activation,
        "SMP audit must compare the executing CPU's live root with recorded state")
require("C5 TicketLock" in smp_activation and "never hold that lock across" in smp_activation,
        "SMP activation must document serialization and IPI lock-order constraints")
require("pub mod smp_activation;" in runtime_mod and "PerCpuActivation" in runtime_mod,
        "runtime module must export the per-CPU activation policy")

require("pub fn destroy_space<" in smp_activation and "self.is_running_anywhere(handle)" in smp_activation,
        "SMP process teardown must reject any address space still running on a CPU")
require("table.get_mut(handle)?.destroy()?" in smp_activation and "table.remove(handle)?" in smp_activation,
        "SMP teardown must retain the handle until E4 cleanup succeeds")
production_ownership = ownership.split("#[cfg(test)]", 1)[0]
require("FrameAllocator::new" not in factory and "FrameAllocator::new" not in production_ownership,
        "runtime production code must not create a second physical allocator")
require("unsafe" not in activation and "write_cr3" not in activation,
        "generic activation policy must not hide hardware CR3 access")
kernel_code = "\n".join(line.split("//", 1)[0] for line in kernel.splitlines())
require(re.search(r"(?<![\w:])runtime::", kernel_code) is None,
        "the default kernel boot path must not call the Phase 1 runtime")
print("PHASE 1 VM RUNTIME STATIC AUDIT PASSED")
