#!/usr/bin/env python3
"""Install G4 into the U1-based EXILE-OS checkout without overwriting work."""
from pathlib import Path
import shutil
import subprocess
import sys

repo = Path.cwd()
pkg = Path(__file__).resolve().parent
kernel_path = repo / "ExileKernel/src/kernel.rs"
build_path = repo / "ExileKernel/scripts/build.py"
test_path = repo / "ExileKernel/scripts/test.py"

if not kernel_path.is_file() or not build_path.is_file() or not test_path.is_file():
    raise SystemExit("Run from the EXILE-OS repository root.")
kernel = kernel_path.read_text(encoding="utf-8")
build = build_path.read_text(encoding="utf-8")
test = test_path.read_text(encoding="utf-8")

# Guard against applying this G4 payload to the stale pre-U1 G3 tree.
for marker in ("mod boot_foundation;", "mod uefi_boot;", "mod g3;"):
    if marker not in kernel:
        raise SystemExit(f"Repository is not based on the expected U1 tree; missing {marker!r}")
if "--uefi" not in build or "--g3" not in build:
    raise SystemExit("Repository build.py does not contain the expected U1/G3 build interface.")

files = [
    "ExileKernel/src/g4/mod.rs", "ExileKernel/src/g4/error.rs",
    "ExileKernel/src/g4/checked.rs", "ExileKernel/src/g4/ident.rs",
    "ExileKernel/src/g4/header.rs", "ExileKernel/src/g4/program_header.rs",
    "ExileKernel/src/g4/parser.rs", "ExileKernel/src/g4/address.rs",
    "ExileKernel/src/g4/permissions.rs", "ExileKernel/src/g4/segment.rs",
    "ExileKernel/src/g4/policy.rs", "ExileKernel/src/g4/validation.rs",
    "ExileKernel/src/g4/load_plan.rs", "ExileKernel/src/g4/populate.rs",
    "ExileKernel/src/g4/rollback.rs", "ExileKernel/src/g4/mapping.rs",
    "ExileKernel/src/g4/image.rs", "ExileKernel/src/g4/loader.rs",
    "ExileKernel/src/g4/process_image.rs", "ExileKernel/src/g4/entry.rs",
    "ExileKernel/src/g4/integration.rs", "ExileKernel/src/g4/tests.rs",
    "ExileKernel/scripts/audit_g4.py", "ExileKernel/scripts/test_g4.py",
    "ExileKernel/scripts/g4_qemu_test.py",
]
for rel in files:
    src, dst = pkg / rel, repo / rel
    if not src.is_file():
        raise SystemExit(f"Package file missing: {rel}")
    if dst.exists() and dst.read_bytes() != src.read_bytes():
        raise SystemExit(f"Refusing to overwrite different existing file: {rel}")

def patch_once(text, old, new, label):
    if new in text:
        return text
    if text.count(old) != 1:
        raise SystemExit(f"Expected exactly one integration anchor in {label}: {old!r}")
    return text.replace(old, new, 1)

# Patch only the seven exact D5 dependency declarations needed by G4.
for name in ("address_space", "elf", "preempt", "process", "sync", "tls", "usermode"):
    old = f'#[cfg(euk_d6)]\n#[allow(dead_code)]\n#[path = "d5/{name}.rs"]\nmod {name};'
    new = f'#[cfg(any(euk_d6, euk_g4))]\n#[allow(dead_code)]\n#[path = "d5/{name}.rs"]\nmod {name};'
    kernel = patch_once(kernel, old, new, "kernel.rs")

kernel = patch_once(
    kernel,
    "// G3 PCI capability and metadata binding foundations; compiled only by --g3.\n",
    "// G4 ELF64 executable loading and process-image handoff; opt-in only.\n"
    "#[cfg(euk_g4)]\n#[allow(dead_code)]\nmod g4;\n"
    "// G3 PCI capability and metadata binding foundations; compiled only by --g3.\n",
    "kernel.rs",
)
build = patch_once(
    build,
    "p.add_argument('--g3', action='store_true', help='G3: compile PCI capability discovery and non-activating driver-binding metadata; implies G1/G2, no device activation')\n",
    "p.add_argument('--g3', action='store_true', help='G3: compile PCI capability discovery and non-activating driver-binding metadata; implies G1/G2, no device activation')\n"
    "p.add_argument('--g4', action='store_true', help='G4: compile strict ELF64 validation and process-image integration; opt-in only')\n",
    "build.py",
)
build = patch_once(
    build,
    "(['--cfg','euk_g3'] if a.g3 else []) + ",
    "(['--cfg','euk_g3'] if a.g3 else []) + (['--cfg','euk_g4'] if a.g4 else []) + ",
    "build.py",
)
block = (
    "\n# Mission G4: strict ELF64 parsing and process-image tests.\n"
    "subprocess.run([sys.executable, root / \"scripts/audit_g4.py\"], check=True)\n"
    "subprocess.run([sys.executable, root / \"scripts/test_g4.py\"], check=True, env={**os.environ, \"EUK_HOST_RUSTC\": rustc})\n"
)
if "strict ELF64 parsing and process-image tests" not in test:
    if "rustc =" not in test:
        raise SystemExit("Cannot locate host rustc selection in scripts/test.py")
    test += block

# Verify the actual G4 source path before any repository writes.
proc_image = (pkg / "ExileKernel/src/g4/process_image.rs").read_text(encoding="utf-8")
loader_source = (pkg / "ExileKernel/src/g4/loader.rs").read_text(encoding="utf-8")

required_process_checks = (
    "loader::load(bytes, &mut space, mem, frames)",
    "table.create(parent, limits, space)",
    "plan.mapped_pages > limits.max_pages",
    "space.mapped_pages() > limits.max_pages",
    "space.destroy(mem, frames)",
)
for needle in required_process_checks:
    if needle not in proc_image:
        raise SystemExit(f"G4 process-image preflight failed: {needle}")
if "spawn_elf" in proc_image:
    raise SystemExit("G4 process-image must not bypass its loader via spawn_elf")

for needle in ("mapping::preflight", "populate::validate_all", "crate::elf::load"):
    if needle not in loader_source:
        raise SystemExit(f"G4 loader preflight failed: {needle}")

# Ensure the test runner defines its shared paths and compiler before G4 tests append.
if test.find("root =") < 0 or test.find("rustc =") < 0:
    raise SystemExit("Test runner root/rustc setup is missing.")
g3_position = test.find("# Mission G3:")
if g3_position < 0 or test.find("rustc =") > g3_position:
    raise SystemExit("Cannot prove rustc is initialized before the appended G4 tests.")

# Run the strengthened audit against the untouched U1 baseline.
subprocess.run(
    [sys.executable, str(pkg / "ExileKernel/scripts/audit_g4.py")],
    cwd=repo,
    check=True,
)

# All preflight checks have passed. Copy new files, then write the three integration files.
for rel in files:
    src, dst = pkg / rel, repo / rel
    if not dst.exists():
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, dst)
kernel_path.write_text(kernel, encoding="utf-8")
build_path.write_text(build, encoding="utf-8")
test_path.write_text(test, encoding="utf-8")
print("G4 installed on the U1 tree; no existing source file was overwritten.")
