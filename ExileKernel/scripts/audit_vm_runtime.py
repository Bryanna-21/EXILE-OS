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
smp = (RUNTIME / "smp_activation.rs").read_text(encoding="utf-8")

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
require("self.inner.memory().audit()" in ownership,
        "process frame source must expose H2 audit validation")
require("H2Memory" in factory and "AddressSpace::create(" in factory,
        "factory must compose H2 ownership with the existing E4 constructor")
production_ownership = ownership.split("#[cfg(test)]", 1)[0]
require("FrameAllocator::new" not in factory and "FrameAllocator::new" not in production_ownership,
        "runtime production code must not create a second physical allocator")
require("unsafe" not in activation and "write_cr3" not in activation,
        "generic activation policy must not hide hardware CR3 access")
require("SingleCpuActivation" in smp and "fallback_roots" in smp,
        "SMP activation must compose one validated loader/root per CPU")
require("active_cpu_count" in smp and "ensure_inactive" in smp,
        "SMP activation must track cross-CPU ownership before teardown")
require("SMP_RUNTIME_HARDWARE_READY: bool = false" in smp,
        "SMP foundation must not claim hardware activation")
require("REQUIRES_REMOTE_TLB_SHOOTDOWN: bool = true" in smp,
        "remote TLB shootdown prerequisite must remain explicit")
backend_test = (ROOT / "scripts" / "test_vm_runtime_backend.py").read_text(encoding="utf-8")
require("runtime::smp_activation::tests::" in backend_test,
        "runtime backend test entry point must execute SMP activation tests")
kernel_code = "\n".join(line.split("//", 1)[0] for line in kernel.splitlines())
require(re.search(r"(?<![\w:])runtime::", kernel_code) is None,
        "the default kernel boot path must not call the Phase 1 runtime")
print("PHASE 1 VM RUNTIME STATIC AUDIT PASSED")
