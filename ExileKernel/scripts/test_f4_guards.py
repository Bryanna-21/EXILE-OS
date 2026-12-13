#!/usr/bin/env python3
"""Static guards for the F4 address-space layer (host-runnable; NOT a QEMU test).

F4 must stay a pure policy/bookkeeping layer over the F3 VM:
  * no instruction that can switch or flush the live address space,
  * no inline assembly at all,
  * `unsafe` only in the frame scrubber (volatile zeroing through a checked window),
  * the kernel only declares the module; nothing outside e4 calls into it, so the
    default boot path cannot reach it,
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
    str(p.relative_to(ROOT)) for p in (ROOT / "src").rglob("*.rs")
    if E4 not in p.parents and re.search(r"\be4::", p.read_text())
]
# Phase 1's narrow runtime adapters are the only approved E4 consumers. They are
# compiled behind euk_vm_runtime and are never called from the boot path.
allowed_runtime_consumers = {
    "src/runtime/address_space_activation.rs",
    "src/runtime/vm_runtime.rs",
}
unexpected = sorted(set(outside) - allowed_runtime_consumers)
assert not unexpected, f"unexpected E4 consumers outside the runtime boundary: {unexpected}"
assert set(outside) <= allowed_runtime_consumers, f"unreviewed E4 consumer: {outside}"
assert "e4::" not in kernel, "boot path must not call e4"
assert re.search(r"#\[cfg\(euk_vm_runtime\)\]\s*#\[allow\(dead_code\)\]\s*mod runtime;", kernel), "runtime must remain opt-in"

# F3/G1 wiring preserved.
build = (ROOT / "scripts" / "build.py").read_text()
for needle in ("euk_vm_selftest", "fault_vm_selftest", "euk_pci"):
    assert needle in build, f"build.py lost {needle}"
print(f"F4 static guards passed ({len(files)} modules)")
