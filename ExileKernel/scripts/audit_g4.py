#!/usr/bin/env python3
"""Static G4 source and integration-boundary audit; not a runtime test."""
from pathlib import Path
import re

root = Path(__file__).resolve().parents[1]
g = root / "src/g4"

required = [
    "mod.rs", "error.rs", "checked.rs", "ident.rs", "header.rs",
    "program_header.rs", "parser.rs", "address.rs", "permissions.rs",
    "segment.rs", "policy.rs", "validation.rs", "load_plan.rs",
    "populate.rs", "rollback.rs", "mapping.rs", "image.rs",
    "loader.rs", "process_image.rs", "entry.rs", "integration.rs",
    "tests.rs",
]

missing = [name for name in required if not (g / name).is_file()]
if missing:
    raise SystemExit("Missing G4 modules: " + ", ".join(missing))

for path in g.glob("*.rs"):
    source = path.read_text(encoding="utf-8")
    if not source.strip():
        raise SystemExit(f"Empty G4 module: {path.name}")
    if path.name != "tests.rs":
        for forbidden in ("std::", "alloc::", "unsafe"):
            if forbidden in source:
                raise SystemExit(
                    f"Unexpected {forbidden!r} in production module: {path.name}"
                )

def require(source, needle, description):
    if needle not in source:
        raise SystemExit("Missing integration requirement: " + description)

loader = (g / "loader.rs").read_text(encoding="utf-8")
process_image = (g / "process_image.rs").read_text(encoding="utf-8")
integration = (g / "integration.rs").read_text(encoding="utf-8")
entry = (g / "entry.rs").read_text(encoding="utf-8")
kernel = (root / "src/kernel.rs").read_text(encoding="utf-8")
build = (root / "scripts/build.py").read_text(encoding="utf-8")

# G4 loader must validate before delegating actual mapping to D5.
require(loader, "mapping::preflight", "G4 mapping preflight")
require(loader, "populate::validate_all", "G4 population validation")
require(loader, "crate::elf::load", "D5 low-level ELF mapping")
require(loader, "journal.reverse()", "reverse-order rollback")
require(loader, "Error::RollbackFailed", "rollback failure reporting")

# G4 process creation must use its loader and the ownership-aware create API.
require(process_image, "loader::load(bytes, &mut space, mem, frames)",
        "process creation invokes the G4 loader")
require(process_image, "table.create(parent, limits, space)",
        "process registration uses ProcessTable::create")
require(process_image, "plan.mapped_pages > limits.max_pages",
        "planned page limit check")
require(process_image, "space.mapped_pages() > limits.max_pages",
        "actual mapped page limit check")
require(process_image, "space.destroy(mem, frames)",
        "address-space cleanup")
if not re.search(r"Err\\(\\(error,\\s*(?:mut\\s+)?space\\)\\)", process_image):
    raise SystemExit(
        "Missing integration requirement: registration failure returns "
        "address-space ownership for cleanup"
    )

if "spawn_elf" in process_image:
    raise SystemExit("G4 process_image must not bypass its loader via spawn_elf")

# Public integration adapter must route through G4 process-image creation.
require(integration, "process_image::spawn", "integration uses G4 process creation")
require(integration, "entry::prepare_launch", "first-thread preparation adapter")
require(entry, "prepare_launch", "first-entry preparation implementation")

# Support both the extracted U1 package state and the installed G4 state.
installed = "mod g4;" in kernel

if installed:
    require(kernel, "#[cfg(euk_g4)]", "kernel gates G4 module")
    require(build, "--g4", "build exposes G4 option")
    require(build, "euk_g4", "build emits G4 cfg")
else:
    require(
        kernel,
        "// G3 PCI capability and metadata binding foundations; compiled only by --g3.\\n",
        "U1 kernel insertion anchor",
    )
    require(build, "--g3", "U1 build insertion anchor")
    if "#[cfg(euk_g4)]" in kernel or "--g4" in build:
        raise SystemExit("Partial G4 installation detected; inspect before proceeding.")

print(
    f"G4 static audit passed: {len(required)} modules; "
    "preflight, D5 mapping, rollback, process ownership and entry adapter verified."
)
print(
    "Integration state: " + ("installed G4" if installed else "U1 pre-install baseline")
)
print("NOTE: Static source audit only; no Rust, QEMU or hardware claim.")
