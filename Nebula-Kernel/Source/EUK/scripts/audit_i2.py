#!/usr/bin/env python3
"""Static architecture, inventory, wiring and content-hash audit for the rebuilt I2 layer."""
from pathlib import Path
import os
import hashlib, json, re, subprocess, sys

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
SRC = ROOT / "src" / "i2"
MANIFEST = ROOT / "I2_MANIFEST.json"
MODULES = (
    "mod.rs", "error.rs", "types.rs", "vector.rs", "vector_allocator.rs", "generation.rs",
    "descriptor.rs", "source.rs", "trigger.rs", "destination.rs", "affinity.rs", "route.rs",
    "routing_table.rs", "controller.rs", "pic.rs", "local_apic.rs", "io_apic.rs", "msi.rs",
    "msix.rs", "policy.rs", "dispatch.rs", "handler.rs", "registration.rs", "eoi.rs",
    "ownership.rs", "manager.rs", "recovery.rs", "audit.rs", "statistics.rs",
)
FILES = ["Nebula-Kernel/Source/EUK/src/i2/" + name for name in MODULES]
FILES += ["Nebula-Kernel/Source/EUK/src/i2/tests.rs", "Nebula-Kernel/Source/EUK/scripts/i2_common.py", "Nebula-Kernel/Source/EUK/scripts/test_i2.py",
          "Nebula-Kernel/Source/EUK/scripts/test_i2_integration.py", "Nebula-Kernel/Source/EUK/scripts/audit_i2.py",
          ".github/actions/euk/action.yml"]
ALLOWED_MODIFIED = {"Nebula-Kernel/Source/EUK/src/kernel.rs", "Nebula-Kernel/Source/EUK/scripts/build.py", ".github/actions/euk/action.yml"}
FORBIDDEN = (
    r"\bunsafe\b", r"asm!|core::arch|global_asm", r"read_volatile|write_volatile",
    r"\b(outb|outw|outl|inb|inw|inl)\b", r"\bIRQS\b", r"idt::|\bIdt\b|set_gate|\blidt\b",
    r"\b(sti|cli|hlt)\b|enable_interrupts|interrupts_enabled", r"\bcr3\b|invlpg|\btlb\b",
    r"FrameAllocator|frame_alloc|crate::h2|crate::h3|H2Memory", r"static\s+mut|thread::spawn",
    r"#!?\[allow\((warnings|unused)", r"serenity",
)
REQUIRED = {
    "manager.rs": ("authorize_planning()", "HardwareAuthorization", "owner_of(", "update_affinity"),
    "policy.rs": ("authorize_planning", "G3Gate", "permit("),
    "dispatch.rs": ("dispatch_frame",),
    "pic.rs": ("mask_irq", "unmask_irq"),
    "io_apic.rs": ("route_gsi", "unroute_gsi"),
    "msi.rs": ("build_message", "enable(", "disable("),
    "destination.rs": ("CpuMap", "from_apic_ids", "is_online"),
    "generation.rs": ("Generation", "checked_add"),
    "ownership.rs": ("DeviceDirectory",),
}
def sha(p): return hashlib.sha256(p.read_bytes().replace(b"\r\n", b"\n")).hexdigest()
def git(*args):
    try: return subprocess.run(["git", "-C", str(REPO), *args], check=True, capture_output=True, text=True).stdout.strip()
    except Exception: return None
def fail(msg): failures.append(msg)
failures = []
for rel in FILES:
    p = REPO / rel
    if not p.is_file() or p.stat().st_size < 80: fail(f"missing/trivial deliverable: {rel}")
for name in MODULES:
    p = SRC / name
    if not p.is_file() or p.stat().st_size < 80: fail(f"missing/trivial production module: {name}")
    elif name not in ("mod.rs", "tests.rs"):
        body = "\n".join(line for line in p.read_text(encoding="utf-8").splitlines() if not line.lstrip().startswith("//"))
        for pattern in FORBIDDEN:
            if re.search(pattern, body, re.IGNORECASE if pattern == "serenity" else 0): fail(f"{name}: forbidden pattern {pattern}")
for name, needles in REQUIRED.items():
    body = (SRC / name).read_text(encoding="utf-8") if (SRC / name).is_file() else ""
    for needle in needles:
        if needle not in body: fail(f"{name}: required integration missing: {needle}")
tests = (SRC / "tests.rs").read_text(encoding="utf-8") if (SRC / "tests.rs").is_file() else ""
test_count = len(re.findall(r"#\[test\]", tests))
if test_count < 36: fail(f"expected at least 25 I2 tests, found {test_count}")
for topic in ("allocator_exhaustion", "generation_never_wraps", "descriptor_rejects", "cpu_selection",
              "routing_table", "eoi_", "recovery_attempts", "g3_gate", "manager_"):
    if topic not in tests: fail(f"required test topic absent: {topic}")
mod = (SRC / "mod.rs").read_text(encoding="utf-8") if (SRC / "mod.rs").is_file() else ""
if "pub const HARDWARE_ACTIVATION_PERMITTED: bool = false;" not in mod: fail("I2 must remain hardware-dormant by default")
kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
if kernel.count("mod i2;") != 1 or "#[cfg(euk_i2)]" not in kernel or "i2::" in kernel: fail("kernel I2 wiring is not a single dormant cfg declaration")
build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
if build.count("euk_i2") != 1 or "if a.i2: a.i1 = True" not in build: fail("build.py I2 flag or implication is invalid")
if "(['--cfg','euk_i2'] if a.i2 else [])" not in build: fail("euk_i2 cfg must be set only by --i2")
if "(a.pci or a.g2 or a.g3)" not in build: fail("existing PCI/G2/G3 build implication changed")
for cargo in (ROOT / "src" / "i2").rglob("Cargo.toml"):
    fail(f"Cargo.toml is forbidden in I2: {cargo}")
head = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or (git("branch", "--show-current") or "").strip()
base = git("merge-base", "origin/main", "HEAD")
if base and head == "delivery/euk-i2-interrupt-management-rebuild-2026-12-16":
    changed = git("diff", "--name-status", base, "--")
    if changed is not None:
        allowed_new = set(FILES) | {"Nebula-Kernel/Source/EUK/I2_MANIFEST.json"}
        for line in changed.splitlines():
            status, rel = line.split("\t", 1)
            if status.startswith("A"):
                if rel not in allowed_new:
                    fail(f"unauthorized new path added: {rel}")
            elif rel not in ALLOWED_MODIFIED:
                fail(f"unauthorized existing path changed: {status} {rel}")
if "--write-manifest" in sys.argv:
    entries = {rel: {"sha256": sha(REPO / rel), "bytes": (REPO / rel).stat().st_size}
               for rel in FILES if (REPO / rel).is_file()}
    manifest = {
        "mission": "EUK-I2",
        "title": "Device Interrupt Management",
        "base_commit": base or "unknown",
        "branch": "delivery/euk-i2-interrupt-management-rebuild-2026-12-16",
        "production_module_count": len(MODULES),
        "test_count": test_count,
        "files": entries,
        "hardware_activation_permitted": False,
        "default_boot_path_changed": False,
        "evidence_scope": "host tests and no_std compilation; no QEMU or physical hardware claim",
    }
    MANIFEST.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {MANIFEST.relative_to(REPO)} ({len(entries)} hashed files)")
elif MANIFEST.is_file():
    data = json.loads(MANIFEST.read_text(encoding="utf-8"))
    # Historical file hashes are authoritative on the original I2 delivery branch.
    # Later PRs still run the I2 structural and behavioral audits, but may update
    # unrelated shared CI inputs without pretending to be the original delivery diff.
    if head == data.get("branch"):
        for rel, info in data.get("files", {}).items():
            p = REPO / rel
            if not p.is_file() or sha(p) != info.get("sha256"): fail(f"manifest hash mismatch: {rel}")
else:
    fail("I2_MANIFEST.json is missing (run --write-manifest after implementation is frozen)")
if failures:
    print("I2 audit FAILED:")
    for item in failures: print(" -", item)
    raise SystemExit(1)
print(f"I2 audit PASS: {len(MODULES)} production modules, {test_count} tests, {len(FILES)} deliverables.")
