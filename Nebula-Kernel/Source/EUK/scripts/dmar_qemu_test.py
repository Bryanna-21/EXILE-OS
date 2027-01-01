#!/usr/bin/env python3
"""Boot QEMU q35 with Intel VT-d and verify live ACPI DMAR discovery."""

import os
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
OUT = pathlib.Path(
    os.environ.get("EUK_DMAR_QEMU_OUTPUT", ROOT / "build" / "dmar-qemu")
).resolve()
QEMU = os.environ.get("EUK_QEMU", "/usr/bin/qemu-system-x86_64")
GRUB = os.environ.get("EUK_GRUB", "/usr/bin/grub-mkrescue")

for executable in (QEMU, GRUB):
    if not pathlib.Path(executable).is_file():
        raise SystemExit(f"Required executable missing: {executable}")

OUT.mkdir(parents=True, exist_ok=True)
CASE = OUT / "q35-intel-iommu"
CASE.mkdir(parents=True, exist_ok=True)

print("========== BUILD IRQ/ACPI KERNEL ==========", flush=True)
subprocess.run(
    [
        sys.executable,
        str(ROOT / "scripts" / "build.py"),
        "--irq",
        "--g2",
        "--test-exit",
        "--output",
        str(CASE),
    ],
    check=True,
)

ELF = CASE / "euk.elf"
if not ELF.is_file():
    raise SystemExit(f"Kernel ELF missing: {ELF}")

STAGE = CASE / "iso-root"
BOOT = STAGE / "boot"
GRUB_DIR = BOOT / "grub"
GRUB_DIR.mkdir(parents=True, exist_ok=True)
shutil.copyfile(ELF, BOOT / "euk.elf")
(GRUB_DIR / "grub.cfg").write_text(
    "set timeout=0\n"
    "set default=0\n"
    'menuentry "Nebula DMAR QEMU validation" {\n'
    "    multiboot /boot/euk.elf\n"
    "    boot\n"
    "}\n",
    encoding="utf-8",
)

ISO = CASE / "nebula-dmar-q35.iso"
subprocess.run(
    [GRUB, "-o", str(ISO), str(STAGE)],
    check=True,
    stdout=subprocess.DEVNULL,
)

COMMAND = [
    QEMU,
    "-machine",
    "q35,accel=tcg",
    "-cpu",
    "qemu64",
    "-m",
    "256M",
    "-cdrom",
    str(ISO),
    "-boot",
    "d",
    "-display",
    "none",
    "-serial",
    "stdio",
    "-monitor",
    "none",
    "-no-reboot",
    "-device",
    "intel-iommu",
    "-netdev",
    "user,id=net0",
    "-device",
    "e1000,netdev=net0",
    "-device",
    "isa-debug-exit,iobase=0xf4,iosize=0x04",
]

print("========== QEMU q35 + Intel IOMMU + e1000 ==========", flush=True)
result = subprocess.run(COMMAND, capture_output=True, text=True, timeout=60)
output = result.stdout + result.stderr
log = CASE / "q35-intel-iommu.serial.log"
log.write_text(output, encoding="utf-8")

if result.returncode != 33:
    raise SystemExit(
        f"FAIL: expected isa-debug-exit status 33, got {result.returncode}. "
        f"Log: {log}\n{output}"
    )

match = re.search(r"EUK: DMAR DRHD=([0-9]+) RMRR=([0-9]+) device-scopes=([0-9]+)", output)
if match is None or int(match.group(1)) == 0:
    raise SystemExit(f"FAIL: valid DMAR inventory marker missing. Log: {log}\n{output}")

for expected in (
    "EUK PCI: discovery complete; drivers_started=0 bus_master=0 BAR_sizing=disabled ECAM=disabled",
    "EUK: irq selftest ok",
    "EUK BOOT_OK",
):
    if expected not in output:
        raise SystemExit(f"FAIL: missing marker {expected!r}. Log: {log}\n{output}")

if re.search(r"vendor=0x0{12}8086 device=0x0{12}100e", output) is None:
    raise SystemExit(f"FAIL: QEMU e1000 82540EM was not enumerated. Log: {log}\n{output}")

for forbidden in ("EUK FAIL:", "EUK TRAP", "EUK: DMAR unavailable"):
    if forbidden in output:
        raise SystemExit(f"FAIL: unexpected marker {forbidden!r}. Log: {log}\n{output}")

print(
    "PASS DMAR/QEMU: "
    f"DRHD={match.group(1)} RMRR={match.group(2)} "
    f"device_scopes={match.group(3)}; e1000 enumerated by firmware; "
    "DMA remains default-deny",
    flush=True,
)
