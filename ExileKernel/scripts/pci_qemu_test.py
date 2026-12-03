#!/usr/bin/env python3
"""Build and boot the opt-in G1 PCI image on QEMU pc and q35, retaining serial logs."""
import os
import pathlib
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
OUT = pathlib.Path(os.environ.get("EUK_G1_QEMU_OUTPUT", ROOT / "build" / "g1-qemu")).resolve()
OUT.mkdir(parents=True, exist_ok=True)
QEMU = os.environ.get("EUK_QEMU", "qemu-system-x86_64")
GRUB = os.environ.get("EUK_GRUB", "grub-mkrescue")

subprocess.run([sys.executable, ROOT / "scripts/build.py", "--output", OUT, "--pci", "--test-exit"], check=True)
stage = OUT / "iso-root"
(stage / "boot/grub").mkdir(parents=True, exist_ok=True)
shutil.copyfile(OUT / "euk.elf", stage / "boot/euk.elf")
(stage / "boot/grub/grub.cfg").write_text(
    'set timeout=0\nset default=0\nmenuentry "EUK G1 PCI discovery" {\n'
    ' multiboot /boot/euk.elf\n boot\n}\n', encoding="utf-8")
subprocess.run([GRUB, "-o", OUT / "euk-g1-pci.iso", stage], check=True)

for machine in ("pc", "q35"):
    command = [QEMU, "-machine", machine, "-accel", "tcg", "-cpu", "qemu64", "-m", "128M",
               "-cdrom", str(OUT / "euk-g1-pci.iso"), "-boot", "d", "-display", "none",
               "-serial", "stdio", "-monitor", "none", "-no-reboot",
               "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04"]
    print("+", " ".join(map(str, command)), flush=True)
    result = subprocess.run(command, capture_output=True, text=True, timeout=40)
    log = result.stdout + result.stderr
    (OUT / f"{machine}.serial.log").write_text(log, encoding="utf-8")
    if result.returncode != 33:
        raise SystemExit(f"{machine}: expected isa-debug-exit status 33, got {result.returncode}\n{log}")
    for expected in ("EUK PCI: discovered=", "EUK PCI: discovery complete", "EUK BOOT_OK"):
        if expected not in log:
            raise SystemExit(f"{machine}: missing serial marker {expected!r}\n{log}")
    if "EUK PCI FAIL" in log or "EUK FAIL" in log:
        raise SystemExit(f"{machine}: kernel reported a failure\n{log}")
    print(f"PASS G1 PCI QEMU {machine}; serial log: {OUT / (machine + '.serial.log')}", flush=True)
