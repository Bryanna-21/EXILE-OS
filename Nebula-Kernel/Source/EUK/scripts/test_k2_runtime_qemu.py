#!/usr/bin/env python3
"""K2 trap/IRQ and timer-driven scheduler QEMU acceptance matrix."""
from pathlib import Path
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "scripts" / "build.py"
QEMU = os.environ.get("EUK_QEMU", "qemu-system-x86_64")
GRUB = os.environ.get("EUK_GRUB", "grub-mkrescue")


def run(command, **kwargs):
    print("+", " ".join(map(str, command)), flush=True)
    return subprocess.run(command, check=True, **kwargs)


def image(work: Path, name: str, flags: list[str]) -> Path:
    output = work / name
    run([sys.executable, str(BUILD), "--output", str(output), "--test-exit", *flags])
    stage = work / (name + "-iso")
    (stage / "boot" / "grub").mkdir(parents=True)
    shutil.copy2(output / "euk.elf", stage / "boot" / "euk.elf")
    (stage / "boot" / "grub" / "grub.cfg").write_text(
        'set timeout=0\nset default=0\nmenuentry "EUK K2 validation" {\n'
        ' multiboot /boot/euk.elf\n boot\n}\n',
        encoding="utf-8",
    )
    iso = work / (name + ".iso")
    run([GRUB, "-o", str(iso), str(stage)])
    return iso


def boot(iso: Path, machine: str, expected: tuple[str, ...], label: str) -> None:
    command = [
        QEMU, "-machine", machine, "-m", "256M", "-cdrom", str(iso),
        "-serial", "stdio", "-display", "none", "-monitor", "none",
        "-no-reboot", "-no-shutdown",
        "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
    ]
    result = subprocess.run(command, capture_output=True, text=True, timeout=30)
    output = result.stdout + result.stderr
    if result.returncode != 33:
        raise SystemExit(f"{label}/{machine}: expected debug-exit 33, got {result.returncode}\n{output}")
    missing = [line for line in expected if line not in output]
    if missing:
        raise SystemExit(f"{label}/{machine}: missing {missing}\n{output}")
    print(f"PASS {label}/{machine}: exit={result.returncode}; " +
          " | ".join(line for line in expected), flush=True)


def main() -> None:
    if shutil.which(QEMU) is None:
        raise SystemExit(f"missing QEMU executable: {QEMU}")
    if shutil.which(GRUB) is None:
        raise SystemExit(f"missing GRUB executable: {GRUB}")
    with tempfile.TemporaryDirectory(prefix="euk-k2-runtime-") as temporary:
        work = Path(temporary)

        traps = image(work, "traps", ["--traps"])
        for machine in ("pc", "q35"):
            boot(traps, machine, ("EUK: GDT/TSS/IDT loaded", "EUK: breakpoint returned"), "K2-TRAP")

        irq = image(work, "irq", ["--irq"])
        for machine in ("pc", "q35"):
            boot(
                irq, machine,
                ("EUK: GDT/TSS/IDT loaded", "EUK: PIC remapped to 0x20", "EUK: PIC timer ok",
                 "EUK: unhandled irq contained", "EUK: irq selftest ok"),
                "K2-TRAP-IRQ",
            )

        k2_trap = image(work, "k2-trap", ["--k2-trap"])
        for machine in ("pc", "q35"):
            boot(
                k2_trap, machine,
                ("EUK: local APIC window mapped", "EUK: timer source HPET",
                 "EUK: PIC timer ok", "EUK: IOAPIC timer delivery ok", "EUK: irq selftest ok"),
                "K2-TRAP-MMIO",
            )

        scheduler = image(work, "scheduler", ["--k2-sched"])
        for machine in ("pc", "q35"):
            boot(
                scheduler, machine,
                ("EUK: irq selftest ok", "EUK K2 IRQ_RETURN_PREEMPTION_OK",
                 "EUK K2 FPU x87+MXCSR isolation OK", "EUK K2 SCHEDULER_OK"),
                "K2-SCHED",
            )

        combined = image(work, "combined", ["--k2-runtime"])
        for machine in ("pc", "q35"):
            boot(
                combined, machine,
                ("EUK: local APIC window mapped", "EUK: IOAPIC timer delivery ok", "EUK: irq selftest ok",
                 "EUK K2 IRQ_RETURN_PREEMPTION_OK", "EUK K2 FPU x87+MXCSR isolation OK",
                 "EUK K2 SCHEDULER_OK"),
                "K2-COMBINED",
            )

    print("K2 trap, IRQ and timer-driven scheduler QEMU matrix PASS")


if __name__ == "__main__":
    main()
