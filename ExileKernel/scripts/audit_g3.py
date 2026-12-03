#!/usr/bin/env python3
"""Static safety and inventory audit for the non-activating G3 layer."""
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
G3_ROOT = ROOT / "src" / "g3"

EXPECTED_FILES = {
    "mod.rs", "error.rs", "bdf.rs", "config.rs", "capability.rs",
    "msi.rs", "msix.rs", "interrupt.rs", "driver.rs", "matching.rs",
    "registry.rs", "binding.rs", "resource.rs", "device.rs",
    "lifecycle.rs", "rollback.rs", "policy.rs", "scan.rs", "mock.rs",
    "tests.rs",
}
actual_files = {path.name for path in G3_ROOT.glob("*.rs")}
if actual_files != EXPECTED_FILES:
    raise SystemExit(
        f"G3 source inventory mismatch: missing={sorted(EXPECTED_FILES - actual_files)}, "
        f"extra={sorted(actual_files - EXPECTED_FILES)}"
    )

for path in sorted(G3_ROOT.glob("*.rs")):
    source = path.read_text(encoding="utf-8")
    if re.search(r"\bunsafe\b", source):
        raise SystemExit(f"unsafe code is not permitted in G3: {path.name}")
    if re.search(r"\b(asm!|write_volatile|read_volatile)\b", source):
        raise SystemExit(f"hardware primitive found in G3: {path.name}")

policy = (G3_ROOT / "policy.rs").read_text(encoding="utf-8")
for token in (
    "EnableBusMaster", "WriteConfig", "ProgramMsi",
    "StartDriver", "SubmitDma", "MapMmio", "PortIo",
):
    if token not in policy:
        raise SystemExit(f"missing explicit deny policy: {token}")

normalized_policy = re.sub(r"\s+", "", policy)
for expression in (
    "bus_master_permitted()->bool{false}",
    "device_start_permitted()->bool{false}",
):
    if expression not in normalized_policy:
        raise SystemExit(f"missing explicit safety invariant: {expression}")

print("G3 static boundary audit passed (20 expected Rust modules; no unsafe or hardware primitives).")
