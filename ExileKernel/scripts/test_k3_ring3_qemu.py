#!/usr/bin/env python3
"""Build and boot the opt-in static-ELF ring-3/SYSCALL smoke path in QEMU."""
from pathlib import Path
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
QEMU = os.environ.get("EUK_QEMU", "qemu-system-x86_64")
GRUB = os.environ.get("EUK_GRUB", "grub-mkrescue")
EXPECTED = (
    "EUK: U4 IDT/GDT/TSS loaded in the high half",
    "EUK: K3 legacy PIC controller ready; IRQ lines remain masked",
    "EUK: K3 PIT timer connected to scheduler and D6 IPC timeouts",
    "EUK: K3 timed D6 IPC receive blocked on B's private kernel stack",
    "EUK: K3 process B timed IPC receive expired on timer tick",
    "EUK: K3 process A resumed after timed scheduler sleep",
    "EUK: K3 process B transferred CANCEL capability to process A",
    "EUK: K3 IPC CANCEL capability received by process A",
    "EUK: K3 unauthorized IPC CANCEL denied by capability rights",
    "EUK: K3 live IPC cancellation woke blocked receiver",
    "EUK: K3 live IPC capability handle closed and revoked",
    "EUK: K3 stale IPC capability rejected after close",
    "EUK: K3 D5 ProcessTable owns two processes and two user threads; pids=",
    "EUK: K3 static ELF loaded; mapped pages=",
    "EUK: K3 process A and B loaded into independent address spaces",
    "EUK: K3 D6 IPC endpoint pair registered for both processes",
    "EUK: K3 dispatcher owns distinct per-process kernel stacks",
    "EUK: K3 thread-to-address-space map published",
    "EUK: K3 activating process B CR3",
    "EUK: K3 D6 IPC receive blocked on B's private kernel stack",
    "EUK: K3 user write syscall accepted: process-A",
    "EUK: K3 unauthorized IPC SEND denied by capability rights",
    "EUK: K3 live IPC request sent with moved capability",
    "EUK: K3 process A blocks on IPC handoff using its own kernel stack",
    "EUK: K3 D6 IPC send/block/wake/resume accepted",
    "EUK: K3 denied IPC send with receive-only capability",
    "EUK: K3 live IPC request received; transferred rights verified",
    "EUK: K3 process B resumed through its saved kernel context",
    "EUK: K3 IPC invalid copy-out pointer rejected",
    "EUK: K3 user write syscall accepted: process-B",
    "EUK: K3 process B private data verified; process A data preserved",
    "EUK: K3 process B marked exiting; its stack and address space await switch completion",
    "EUK: K3 user fault contained; dispatcher will resume process A on its own kernel stack",
    "EUK: K3 user fault isolated; surviving process A resumed",
    "EUK: K3 process B deferred reap/reclaim completed",
    "EUK: K3 per-process kernel stacks distinct and switched ok",
    "EUK: K3 per-process kernel stacks switched and reclaimed",
    "EUK: K3 D5 ProcessTable exit/reap/reclaim ok",
    "EUK: K3 dual-process CR3 handoff and isolation ok",
)


def main():
    build_source = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
    entry_source = (ROOT / "src" / "arch" / "x86_64" / "entry.S").read_text(encoding="utf-8")
    if "(['-DEUK_K3_RUNTIME'] if a.k3_runtime else [])" not in build_source:
        raise SystemExit("K3 runtime must select its bootstrap stack profile only when --k3-runtime is enabled")
    if "a.irq = True" not in build_source or "euk_irq" not in build_source:
        raise SystemExit("K3 runtime must enable the existing C3 PIC/IRQ timer path")
    if "#ifdef EUK_K3_RUNTIME" not in entry_source or "kstack: .skip 262144" not in entry_source:
        raise SystemExit("K3 opt-in bootstrap stack profile is missing")
    if "kstack: .skip 65536" not in entry_source:
        raise SystemExit("default high-half kernel stack must remain 64 KiB")
    for tool in (QEMU, GRUB, "nasm", "ld"):
        if shutil.which(tool) is None:
            raise SystemExit("missing K3 ring-3 QEMU prerequisite: " + tool)

    with tempfile.TemporaryDirectory(prefix="euk-k3-ring3-") as temporary:
        out = Path(temporary)
        subprocess.run(
            [sys.executable, str(ROOT / "scripts" / "build.py"),
             "--k3-runtime", "--test-exit", "--output", str(out / "build")],
            cwd=ROOT, check=True,
        )
        iso_root = out / "iso-root"
        (iso_root / "boot" / "grub").mkdir(parents=True)
        shutil.copyfile(out / "build" / "euk.elf", iso_root / "boot" / "euk.elf")
        grub_cfg = (
            "set timeout=0\nset default=0\n"
            'menuentry "EUK K3 dual-process ring-3 isolation" {\n'
            "  multiboot /boot/euk.elf\n  boot\n}\n"
        )
        (iso_root / "boot" / "grub" / "grub.cfg").write_text(grub_cfg, encoding="utf-8")
        iso = out / "euk-k3-ring3.iso"
        subprocess.run([GRUB, "-o", str(iso), str(iso_root)], check=True, stdout=subprocess.DEVNULL)

        for machine in ("pc", "q35"):
            debug_log = out / (machine + ".qemu-debug.log")
            command = [
                QEMU, "-machine", machine, "-accel", "tcg", "-cpu", "qemu64",
                "-m", "256M", "-cdrom", str(iso), "-boot", "d", "-display", "none",
                "-serial", "stdio", "-monitor", "none", "-no-reboot",
                "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
                "-d", "int", "-D", str(debug_log),
            ]
            result = subprocess.run(command, capture_output=True, text=True, timeout=45)
            log = result.stdout + result.stderr
            if result.returncode != 33 and debug_log.exists():
                log += "\nQEMU interrupt trace:\n" + debug_log.read_text(encoding="utf-8", errors="replace")
            (out / (machine + ".log")).write_text(log, encoding="utf-8")
            if result.returncode != 33:
                raise SystemExit(
                    f"K3 ring-3 QEMU failed on {machine}: exit={result.returncode}\n{log}"
                )
            for token in EXPECTED:
                if token not in result.stdout:
                    raise SystemExit(f"K3 ring-3 QEMU missing {token!r} on {machine}\n{log}")
            if "EUK FAIL" in result.stdout:
                raise SystemExit(f"K3 ring-3 QEMU reported failure on {machine}\n{log}")
            print(f"PASS K3 dual ring-3 ProcessTable: {machine}; exit=33; per-process kernel stacks, D5 isolation/reclamation, D6 live capability IPC and process-local #UD containment", flush=True)

        # Repeat the live K3 process lifecycle with the existing K4 SMP owners and two
        # QEMU CPUs. K3 process threads remain BSP-owned; APs must nevertheless service
        # the remote TLB shootdown before D5 releases each process address space.
        smp_build = out / "build-k4-smp"
        subprocess.run(
            [sys.executable, str(ROOT / "scripts" / "build.py"),
             "--k3-runtime", "--k4", "--smp", "--test-exit", "--output", str(smp_build)],
            cwd=ROOT, check=True,
        )
        smp_iso_root = out / "iso-root-k4-smp"
        (smp_iso_root / "boot" / "grub").mkdir(parents=True)
        shutil.copyfile(smp_build / "euk.elf", smp_iso_root / "boot" / "euk.elf")
        (smp_iso_root / "boot" / "grub" / "grub.cfg").write_text(
            "set timeout=0\nset default=0\n"
            'menuentry "EUK K3 ring-3 with K4 SMP reclamation" {\n'
            "  multiboot /boot/euk.elf\n  boot\n}\n",
            encoding="utf-8",
        )
        smp_iso = out / "euk-k3-ring3-k4-smp.iso"
        subprocess.run(
            [GRUB, "-o", str(smp_iso), str(smp_iso_root)],
            check=True, stdout=subprocess.DEVNULL,
        )
        smp_expected = EXPECTED + (
            "EUK: SMP startup ok",
            "EUK: SMP sched ok cpus=2 ",
            "EUK: SMP tlb shootdown ok",
            "EUK: K4 remote TLB shootdown acknowledged before address-space reclaim",
        )
        for machine in ("pc", "q35"):
            debug_log = out / (machine + "-k4-smp.qemu-debug.log")
            command = [
                QEMU, "-machine", machine, "-accel", "tcg", "-cpu", "qemu64",
                "-smp", "2", "-m", "256M", "-cdrom", str(smp_iso), "-boot", "d",
                "-display", "none", "-serial", "stdio", "-monitor", "none", "-no-reboot",
                "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
                "-d", "int", "-D", str(debug_log),
            ]
            result = subprocess.run(command, capture_output=True, text=True, timeout=90)
            log = result.stdout + result.stderr
            if result.returncode != 33 and debug_log.exists():
                log += "\nQEMU interrupt trace:\n" + debug_log.read_text(encoding="utf-8", errors="replace")
            (out / (machine + "-k4-smp.log")).write_text(log, encoding="utf-8")
            if result.returncode != 33:
                raise SystemExit(
                    f"K3/K4 SMP QEMU failed on {machine}: exit={result.returncode}\n{log}"
                )
            for token in smp_expected:
                if token not in result.stdout:
                    raise SystemExit(f"K3/K4 SMP QEMU missing {token!r} on {machine}\n{log}")
            ack = "EUK: K4 remote TLB shootdown acknowledged before address-space reclaim"
            process_b_reclaim = "EUK: K3 process B deferred reap/reclaim completed"
            if result.stdout.count(ack) < 2:
                raise SystemExit(f"K3/K4 SMP QEMU expected acknowledgements for both process spaces on {machine}\n{log}")
            if result.stdout.index(ack) > result.stdout.index(process_b_reclaim):
                raise SystemExit(f"K3/K4 SMP QEMU reclaimed process B before the remote TLB acknowledgement on {machine}\n{log}")
            if "EUK FAIL" in result.stdout:
                raise SystemExit(f"K3/K4 SMP QEMU reported failure on {machine}\n{log}")
            print(f"PASS K3/K4 two-vCPU ring-3 teardown: {machine}; remote TLB acknowledgements precede D5 frame reclamation", flush=True)


if __name__ == "__main__":
    main()
