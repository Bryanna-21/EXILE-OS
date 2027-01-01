#!/usr/bin/env python3
"""G1 host tests and no_std compile check; never executes privileged port I/O."""
import os
import pathlib
import subprocess
import shutil

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
BUILD = pathlib.Path(os.environ.get("EUK_G1_TEST_BUILD", ROOT / "build" / "g1-host")).resolve()
BUILD.mkdir(parents=True, exist_ok=True)
RUSTC = os.environ.get("EUK_HOST_RUSTC", "rustc")

modules = {
    "hal_pci": REPO / "Meta/Exile/platform/src/hal/pci.rs",
    "device_id": ROOT / "src/e2/device_id.rs",
    "device": ROOT / "src/e2/device.rs",
    "device_registry": ROOT / "src/e2/device_registry.rs",
    "bus": ROOT / "src/e2/bus.rs",
    "msi": ROOT / "src/smp/msi.rs",
    "pci": ROOT / "src/pci.rs",
}
missing = [str(p) for p in modules.values() if not p.is_file()]
if missing:
    raise SystemExit("Missing G1 source inputs:\n" + "\n".join(missing))

def path_attr(path: pathlib.Path) -> str:
    resolved = str(path.resolve())
    cygpath = shutil.which("cygpath")
    if cygpath:
        resolved = subprocess.run(
            [cygpath, "-m", resolved],
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip()
    return resolved.replace("\\", "\\\\").replace('"', '\\"')

root_decls = ["#![allow(dead_code)]"]
root_decls.append(f'#[path = "{path_attr(modules["hal_pci"])}"] pub mod hal_pci;')
root_decls.append("pub mod e2 {")
for name in ("device_id", "device", "device_registry", "bus"):
    root_decls.append(f'    #[path = "{path_attr(modules[name])}"] pub mod {name};')
root_decls.append("}")
root_decls.append("pub mod irq {")
root_decls.append("    #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum VectorClass { Exception, Legacy, Dynamic, Reserved, Spurious }")
root_decls.append("    pub const fn classify_vector(vector: u8) -> VectorClass {")
root_decls.append("        match vector { 0..=0x1f => VectorClass::Exception, 0x20..=0x2f => VectorClass::Legacy, 0x30..=0xef => VectorClass::Dynamic, 0xf0..=0xfe => VectorClass::Reserved, 0xff => VectorClass::Spurious }")
root_decls.append("    }")
root_decls.append("}")
root_decls.append("pub mod smp {")
root_decls.append(f'    #[path = "{path_attr(modules["msi"])}"] pub mod msi;')
root_decls.append("}")
root_decls.append(f'#[path = "{path_attr(modules["pci"])}"] pub mod pci;')

host_root = BUILD / "g1_host_root.rs"
host_root.write_text("\n".join(root_decls) + "\n", encoding="utf-8")
host_exe = BUILD / ("g1-pci-tests.exe" if (os.name == "nt" or os.environ.get("MSYSTEM")) else "g1-pci-tests")
print("== G1 host tests (real C5 MSI module; PCI hardware I/O remains unexecuted)", flush=True)
host_compile = [RUSTC, "--edition=2024", "--test", "-D", "warnings"]
linker = os.environ.get("EUK_HOST_LINKER")
if linker:
    host_compile.extend(["-C", f"linker={linker}"])
host_compile.extend([str(host_root), "-o", str(host_exe)])
subprocess.run(host_compile, check=True)
listed = subprocess.run([str(host_exe), "--list", "--format=terse"], check=True, capture_output=True, text=True).stdout.splitlines()
test_count = sum(1 for line in listed if line.endswith(": test"))
if test_count < 35:
    raise SystemExit(f"G1 regression guard: expected at least 35 tests across PCI/HAL/E2/C5, found {test_count}")
print(f"G1 test inventory: {test_count} tests", flush=True)
host_result = subprocess.run(
    [str(host_exe), "--test-threads=1"], capture_output=True, text=True
)
print(host_result.stdout, end="", flush=True)
if host_result.returncode:
    print(host_result.stderr, end="", flush=True)
    raise SystemExit(f"G1 PCI host tests failed with exit code {host_result.returncode}")

nostd_root = BUILD / "g1_nostd_root.rs"
# Compile the production PCI adapter against the actual repository C5 MSI implementation.
# Only the IRQ vector-classification leaf is stubbed; PortPci and its inline port-I/O assembly
# are compiled from src/smp/msi.rs, never executed by this host-side compile check.
nostd_root.write_text(
    "#![no_std]\n#![allow(dead_code)]\n" + "\n".join(root_decls[1:]) + "\n",
    encoding="utf-8",
)
subprocess.run([
    RUSTC, "--edition=2024", "--crate-type=lib", "--emit=metadata", "-D", "warnings",
    "--cfg", "euk_pci", str(nostd_root), "-o", str(BUILD / "g1_nostd.rmeta"),
], check=True)
print(f"G1 host tests and no_std compile check passed ({test_count} host tests).", flush=True)
