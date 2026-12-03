#!/usr/bin/env python3
"""Boot G2 under QEMU and verify PCI discovery."""

import argparse
import os
import pathlib
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]

parser = argparse.ArgumentParser()
parser.add_argument("--output", default=str(ROOT / "build/g2-qemu"))
args = parser.parse_args()

base = pathlib.Path(args.output).resolve()
base.mkdir(parents=True, exist_ok=True)

qemu = os.environ.get("EUK_QEMU", "/usr/bin/qemu-system-x86_64")
grub = os.environ.get("EUK_GRUB", "/usr/bin/grub-mkrescue")

for executable in (qemu, grub):
    if not pathlib.Path(executable).is_file():
        raise SystemExit(f"Required executable missing: {executable}")

case = base / "g2"
case.mkdir(parents=True, exist_ok=True)

print("========== BUILD G2 KERNEL ==========", flush=True)
subprocess.run([
    sys.executable,
    str(ROOT / "scripts/build.py"),
    "--g2",
    "--test-exit",
    "--output",
    str(case),
], check=True)

elf = case / "euk.elf"
if not elf.is_file():
    raise SystemExit(f"G2 ELF missing: {elf}")

print("========== PACKAGE G2 ISO ==========", flush=True)
stage = case / "iso-root"
boot = stage / "boot"
grub_dir = boot / "grub"
grub_dir.mkdir(parents=True, exist_ok=True)

shutil.copyfile(elf, boot / "euk.elf")

(grub_dir / "grub.cfg").write_text(
    "set timeout=0\n"
    "set default=0\n"
    'menuentry "EUK G2 PCI resource integration" {\n'
    "    multiboot /boot/euk.elf\n"
    "    boot\n"
    "}\n",
    encoding="utf-8",
)

iso = case / "g2-euk.iso"
subprocess.run(
    [grub, "-o", str(iso), str(stage)],
    check=True,
    stdout=subprocess.DEVNULL,
)

required = (
    "EUK PCI: discovered=",
    "EUK PCI: discovery complete; drivers_started=0 "
    "bus_master=0 BAR_sizing=disabled ECAM=disabled",
    "EUK BOOT_OK",
)

print("========== QEMU G2 BOOT TESTS ==========", flush=True)

for machine in ("pc", "q35"):
    command = [
        qemu,
        "-machine", machine,
        "-accel", "tcg",
        "-cpu", "qemu64",
        "-m", "128M",
        "-cdrom", str(iso),
        "-boot", "d",
        "-display", "none",
        "-serial", "stdio",
        "-monitor", "none",
        "-no-reboot",
        "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
    ]

    print(f"Running G2 on {machine}...", flush=True)
    result = subprocess.run(
        command,
        capture_output=True,
        text=True,
        timeout=30,
    )

    output = result.stdout + result.stderr
    log = case / f"{machine}.log"
    log.write_text(output, encoding="utf-8")

    if result.returncode != 33:
        raise SystemExit(
            f"FAIL {machine}: expected exit 33, got {result.returncode}. "
            f"Log: {log}\n{output}"
        )

    for marker in required:
        if marker not in output:
            raise SystemExit(
                f"FAIL {machine}: missing marker {marker!r}. "
                f"Log: {log}\n{output}"
            )

    for forbidden in ("EUK PCI FAIL", "EUK FAIL:", "EUK TRAP"):
        if forbidden in output:
            raise SystemExit(
                f"FAIL {machine}: unexpected marker {forbidden!r}. "
                f"Log: {log}\n{output}"
            )

    print(
        f"PASS G2/{machine}: exit=33; PCI discovery and safety markers verified",
        flush=True,
    )

print("G2 QEMU INTEGRATION PASS: pc and q35", flush=True)
