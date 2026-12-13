#!/usr/bin/env python3
"""Static guards for the F4 address-space layer (host-runnable; NOT a QEMU test).

F4 must stay a pure policy/bookkeeping layer over the F3 VM:
  * no instruction that can switch or flush the live address space,
  * no inline assembly at all,
  * `unsafe` only in the frame scrubber (volatile zeroing through a checked window),
  * the default boot path cannot reach it; only the opt-in VM runtime and the
    separately gated K4 cross-CPU reclamation adapter may consume E4 types,
  * F3 and G1 configuration wiring is untouched.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
E4 = ROOT / "src" / "e4"
files = sorted(E4.glob("*.rs"))
assert len(files) >= 24, f"expected the full F4 module set, found {len(files)}"

forbidden = re.compile(
    r"\bcr3\b|\binvlpg\b|\bwrite_cr3\b|\bLocalTlb\b|\basm!|\bglobal_asm!|\bcore::arch\b"
)
for f in files:
    for n, line in enumerate(f.read_text().splitlines(), 1):
        code = line.split("//")[0]
        if forbidden.search(code):
            sys.exit(f"{f.relative_to(ROOT)}:{n}: forbidden hardware access: {line.strip()}")

unsafe_files = {
    f.name for f in files
    if re.search(r"\bunsafe\b", re.sub(r"//.*", "", f.read_text()))
}
# test-only modules may construct windows over heap memory
allowed_unsafe = {"scrub.rs", "tests.rs"}
assert unsafe_files <= allowed_unsafe, f"unexpected unsafe in {sorted(unsafe_files - allowed_unsafe)}"

scrub = (E4 / "scrub.rs").read_text()
assert len(re.findall(r"unsafe \{", scrub)) == 1 and "// SAFETY:" in scrub

# Substantive-file guard: no placeholder modules.
for f in files:
    body = [l for l in f.read_text().splitlines() if l.strip() and not l.strip().startswith("//")]
    assert len(body) >= 25, f"{f.name} is too small to be a real module ({len(body)} lines)"

kernel = (ROOT / "src" / "kernel.rs").read_text()
assert re.search(r"^mod e4;$", kernel, re.M), "kernel must declare the e4 module"
outside = [
    str(p.relative_to(ROOT)).replace("\\", "/") for p in (ROOT / "src").rglob("*.rs")
    if E4 not in p.parents and re.search(r"\be4::", p.read_text())
]
allowed_k4_consumer = "src/k4/cross_cpu_teardown.rs"
unexpected = [
    path for path in outside
    if not path.startswith("src/runtime/") and path != allowed_k4_consumer
]
assert not unexpected, f"e4 is called from an unauthorized module: {unexpected}"

runtime_consumers = [path for path in outside if path.startswith("src/runtime/")]
if runtime_consumers:
    assert re.search(
        r"^#\[cfg\(euk_vm_runtime\)\]\s*#\[allow\(dead_code\)\]\s*mod runtime;$",
        kernel,
        re.M,
    ), "runtime E4 consumers must remain behind cfg(euk_vm_runtime)"

if allowed_k4_consumer in outside:
    k4_mod = (ROOT / "src" / "k4" / "mod.rs").read_text()
    assert re.search(
        r"#\[cfg\(euk_k4_smp\)\]\s*pub mod cross_cpu_teardown;",
        k4_mod,
    ), "K4 E4 reclamation consumer must remain behind cfg(euk_k4_smp)"

assert "e4::" not in kernel, "boot path must not call e4"

# F3/G1 wiring preserved.
build = (ROOT / "scripts" / "build.py").read_text()
for needle in ("euk_vm_selftest", "fault_vm_selftest", "euk_pci"):
    assert needle in build, f"build.py lost {needle}"
print(f"F4 static guards passed ({len(files)} modules)")
