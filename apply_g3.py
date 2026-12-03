#!/usr/bin/env python3
"""Apply the G3 overlay after validating every integration anchor."""
from pathlib import Path
import os

ROOT = Path(__file__).resolve().parent
KERNEL_ROOT = ROOT / "ExileKernel"
G3_ROOT = KERNEL_ROOT / "src" / "g3"

EXPECTED_MODULES = {
    "mod.rs", "error.rs", "bdf.rs", "config.rs", "capability.rs",
    "msi.rs", "msix.rs", "interrupt.rs", "driver.rs", "matching.rs",
    "registry.rs", "binding.rs", "resource.rs", "device.rs",
    "lifecycle.rs", "rollback.rs", "policy.rs", "scan.rs", "mock.rs",
    "tests.rs",
}
actual_modules = {path.name for path in G3_ROOT.glob("*.rs")} if G3_ROOT.is_dir() else set()
if actual_modules != EXPECTED_MODULES:
    missing = sorted(EXPECTED_MODULES - actual_modules)
    extra = sorted(actual_modules - EXPECTED_MODULES)
    raise SystemExit(f"G3 source inventory mismatch; missing={missing}, extra={extra}")

for required in (
    KERNEL_ROOT / "scripts" / "test_g3.py",
    KERNEL_ROOT / "scripts" / "audit_g3.py",
):
    if not required.is_file():
        raise SystemExit(f"Required G3 validation file is missing: {required.relative_to(ROOT)}")

changes = []

def plan_edit(relative_path, old, new, label):
    path = KERNEL_ROOT / relative_path
    if not path.is_file():
        raise SystemExit(f"Required repository file is missing: {path.relative_to(ROOT)}")
    existing_index = next(
        (index for index, (planned_path, _, _) in enumerate(changes) if planned_path == path),
        None,
    )
    source = changes[existing_index][1] if existing_index is not None else path.read_text(encoding="utf-8")
    if new in source:
        print("already applied:", label)
        return
    if source.count(old) != 1:
        raise SystemExit(
            f"Refusing partial/ambiguous installation: expected one anchor in "
            f"{path.relative_to(ROOT)} for {label}; found {source.count(old)}"
        )
    updated = (path, source.replace(old, new, 1), label)
    if existing_index is None:
        changes.append(updated)
    else:
        changes[existing_index] = updated

plan_edit(
    Path("src/kernel.rs"),
    "#[allow(dead_code)]\nmod dma;\n",
    "#[allow(dead_code)]\nmod dma;\n"
    "// G3 PCI capability and metadata binding foundations; compiled only by --g3.\n"
    "#[cfg(euk_g3)]\n"
    "#[allow(dead_code)]\n"
    "mod g3;\n",
    "kernel module gate",
)

build_anchor = (
    "p.add_argument('--g2', action='store_true', "
    "help='G2: compile PCI resource/DMA foundations and run the existing "
    "read-only PCI discovery path; no drivers or bus mastering')\n"
)
build_replacement = build_anchor + (
    "p.add_argument('--g3', action='store_true', "
    "help='G3: compile PCI capability discovery and non-activating driver-binding "
    "metadata; implies G1/G2, no device activation')\n"
)
plan_edit(Path("scripts/build.py"), build_anchor, build_replacement, "build.py --g3 option")

cfg_anchor = (
    "cfg = (['--cfg','euk_pci'] if (a.pci or a.g2) else []) "
    "+ (['--cfg','euk_g2'] if a.g2 else [])"
)
cfg_replacement = (
    "cfg = (['--cfg','euk_pci'] if (a.pci or a.g2 or a.g3) else []) "
    "+ (['--cfg','euk_g2'] if (a.g2 or a.g3) else []) "
    "+ (['--cfg','euk_g3'] if a.g3 else [])"
)
plan_edit(Path("scripts/build.py"), cfg_anchor, cfg_replacement, "build.py cfg wiring")

test_anchor = (
    'subprocess.run([sys.executable, root / "scripts/test_g2.py"], check=True,\n'
    '               env={**os.environ, "EUK_HOST_RUSTC": rustc})'
)
test_replacement = test_anchor + (
    '\n\n# Mission G3: capability parsing, MSI/MSI-X geometry, binding and policy.\n'
    'subprocess.run([sys.executable, root / "scripts/test_g3.py"], check=True,\n'
    '               env={**os.environ, "EUK_HOST_RUSTC": rustc})\n'
    'subprocess.run([sys.executable, root / "scripts/audit_g3.py"], check=True)'
)
plan_edit(Path("scripts/test.py"), test_anchor, test_replacement, "test.py G3 integration")

boot_path = KERNEL_ROOT / "scripts" / "boot_test.py"
if not boot_path.is_file():
    raise SystemExit("Required repository file is missing: ExileKernel/scripts/boot_test.py")
boot_source = boot_path.read_text(encoding="utf-8")
boot_marker = (
    "# G3: compile the opt-in PCI capability/binding code into the image and prove the\n"
    "# ordinary boot path remains unchanged. This is a build/boot regression, not device testing.\n"
)
boot_block = boot_marker + '''case=base/'g3'; case.mkdir(exist_ok=True)
subprocess.run(['python3',r/'scripts/build.py','--output',case,'--test-exit','--g3'],check=True)
stage=case/'iso-root'; (stage/'boot/grub').mkdir(parents=True,exist_ok=True)
shutil.copyfile(case/'euk.elf',stage/'boot/euk.elf')
(stage/'boot/grub/grub.cfg').write_text('set timeout=0\\nset default=0\\nmenuentry "EUK G3 compile-only regression" {\\n multiboot /boot/euk.elf\\n boot\\n}\\n')
subprocess.run([grub,'-o',case/'euk.iso',stage],check=True,stdout=subprocess.DEVNULL)
cmd=[qemu,'-machine','q35','-accel','tcg','-cpu','qemu64','-m','128M','-cdrom',str(case/'euk.iso'),'-boot','d','-display','none','-serial','stdio','-monitor','none','-no-reboot','-device','isa-debug-exit,iobase=0xf4,iosize=0x04']
result=subprocess.run(cmd,capture_output=True,text=True,timeout=40)
(case/'q35.log').write_text(result.stdout+result.stderr)
assert result.returncode==33 and 'EUK BOOT_OK' in result.stdout and 'EUK FAIL' not in result.stdout, ('g3 boot regression',result.returncode,result.stdout,result.stderr)
print('PASS g3/q35: G3 compiled; ordinary boot path remains unchanged',flush=True)
'''
if boot_marker not in boot_source:
    changes.append((boot_path, boot_source.rstrip() + "\n\n" + boot_block, "boot_test.py G3 regression"))
elif boot_block not in boot_source:
    raise SystemExit("Found a partial G3 boot-test marker; refusing to modify boot_test.py")

# All anchors are checked before any file is changed, avoiding half-installed overlays.
for path, content, label in changes:
    temporary = path.with_name(path.name + ".g3-tmp")
    temporary.write_text(content, encoding="utf-8", newline="\n")
    os.replace(temporary, path)
    print("updated:", label)

print("G3 overlay installed. No commits, pushes, merges, or Git refs were changed.")
