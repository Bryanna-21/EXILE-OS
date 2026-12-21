#!/usr/bin/env python3
"""Build and boot K3 ring-3 smoke profiles, including K4 remote-TLB reclamation."""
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
    "EUK: K-SERVICE directory REGISTER/LOOKUP rights enforced",
    "EUK: K-SERVICE EchoService registered; D6 directory CONNECT/ACCEPT completed",
    "EUK: K-SERVICE D6 directory and connected endpoints registered for both processes",
    "EUK: K-SERVICE EchoService sent D6 Response from ring 3",
    "EUK: K-SERVICE ring-3 EchoService request/response completed",
    "EUK: K-SERVICE EchoService crash detected; D6 process resources revoked",
    "EUK: K3 dispatcher owns distinct per-process kernel stacks",
    "EUK: K3 canonical address-space identities registered",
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
K4_EXPECTED = (
    "EUK: K4 remote TLB shootdown acknowledged before address-space reclaim",
    "EUK: K3 AP schedulers online",
    "EUK: K3 AP ring-3 process and syscall path verified",
)


def boot_profile(out: Path, profile: str, build_args: list[str], vcpus: int,
                 extra_expected: tuple[str, ...] = ()) -> None:
    build_dir = out / (profile + "-build")
    subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "build.py"), *build_args,
         "--test-exit", "--output", str(build_dir)],
        cwd=ROOT, check=True,
    )
    iso_root = out / (profile + "-iso-root")
    (iso_root / "boot" / "grub").mkdir(parents=True)
    shutil.copyfile(build_dir / "euk.elf", iso_root / "boot" / "euk.elf")
    grub_cfg = (
        "set timeout=0\nset default=0\n"
        f'menuentry "EUK {profile} ring-3 isolation" {{\n'
        "  multiboot /boot/euk.elf\n  boot\n}\n"
    )
    (iso_root / "boot" / "grub" / "grub.cfg").write_text(grub_cfg, encoding="utf-8")
    iso = out / (profile + ".iso")
    subprocess.run([GRUB, "-o", str(iso), str(iso_root)], check=True, stdout=subprocess.DEVNULL)

    for machine in ("pc", "q35"):
        debug_log = out / f"{profile}-{machine}.qemu-debug.log"
        command = [
            QEMU, "-machine", machine, "-accel", "tcg", "-cpu", "qemu64",
            "-smp", str(vcpus), "-m", "256M", "-cdrom", str(iso), "-boot", "d",
            "-display", "none", "-serial", "stdio", "-monitor", "none", "-no-reboot",
            "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
            "-d", "int", "-D", str(debug_log),
        ]
        result = subprocess.run(command, capture_output=True, text=True, timeout=90)
        log = result.stdout + result.stderr
        if result.returncode != 33 and debug_log.exists():
            trace = debug_log.read_text(encoding="utf-8", errors="replace")
            log += "\nQEMU interrupt trace (last 12000 characters):\n" + trace[-12000:]
        # Keep CI diagnostics bounded: full QEMU interrupt traces can exceed
        # GitHub's job-log download limit and hide the actual boot failure.
        log = log[-20000:]
        (out / f"{profile}-{machine}.log").write_text(log, encoding="utf-8")
        if result.returncode != 33:
            raise SystemExit(
                f"{profile} ring-3 QEMU failed on {machine}/{vcpus} vCPUs: "
                f"exit={result.returncode}\n{log}"
            )
        for token in EXPECTED + extra_expected:
            if token not in result.stdout:
                raise SystemExit(
                    f"{profile} ring-3 QEMU missing {token!r} on {machine}/{vcpus} vCPUs\n{log}"
                )
        if profile == "k3-k4-smp":
            ap_entries = result.stdout.count(K4_EXPECTED[1])
            if ap_entries != 1:
                raise SystemExit(
                    f"{profile} reported {ap_entries} AP scheduler barrier completions, expected one on {machine}\n{log}"
                )
            ap_ring3 = result.stdout.count(K4_EXPECTED[2])
            if ap_ring3 != 1:
                raise SystemExit(
                    f"{profile} reported {ap_ring3} AP ring-3 process completions, expected one on {machine}\n{log}"
                )
            ack = K4_EXPECTED[0]
            process_b_reclaim = "EUK: K3 process B deferred reap/reclaim completed"
            process_b_index = result.stdout.index(process_b_reclaim)
            acknowledgements_before_b = result.stdout[:process_b_index].count(ack)
            if acknowledgements_before_b < 2:
                raise SystemExit(
                    f"{profile} expected AP-process and process-B TLB acknowledgements before process-B reclaim on {machine}\\n{log}"
                )
        if "EUK FAIL" in result.stdout:
            raise SystemExit(f"{profile} ring-3 QEMU reported failure on {machine}\n{log}")
        print(
            f"PASS {profile}: {machine}/{vcpus} vCPUs; D5 process isolation/reclamation, "
            "D6 live capability IPC and process-local #UD containment",
            flush=True,
        )


def main() -> None:
    build_source = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
    entry_source = (ROOT / "src" / "arch" / "x86_64" / "entry.S").read_text(encoding="utf-8")
    if "(['-DEUK_K3_RUNTIME'] if a.k3_runtime else [])" not in build_source:
        raise SystemExit("K3 runtime must select its bootstrap stack profile only when --k3-runtime is enabled")
    if "a.irq = True" not in build_source or "euk_irq" not in build_source:
        raise SystemExit("K3 runtime must enable the existing C3 PIC/IRQ timer path")
    if "a.k4_smp = True" not in build_source or "euk_k4_smp" not in build_source:
        raise SystemExit("K4 SMP adapters must be selected by the opt-in --k4 profile")
    if "a.k3_runtime and a.k4_smp" not in build_source:
        raise SystemExit("high-half SMP is permitted only for the K3 runtime with K4 SMP integration")
    if "#ifdef EUK_K3_RUNTIME" not in entry_source or "kstack: .skip 262144" not in entry_source:
        raise SystemExit("K3 opt-in bootstrap stack profile is missing")
    if "kstack: .skip 65536" not in entry_source:
        raise SystemExit("default high-half kernel stack must remain 64 KiB")
    for tool in (QEMU, GRUB, "nasm", "ld"):
        if shutil.which(tool) is None:
            raise SystemExit("missing K3 ring-3 QEMU prerequisite: " + tool)

    with tempfile.TemporaryDirectory(prefix="euk-k3-k4-ring3-") as temporary:
        out = Path(temporary)
        boot_profile(out, "k3-bsp", ["--k3-runtime", "--k-service"], 1)
        boot_profile(
            out, "k3-k4-smp", ["--k3-runtime", "--k4", "--smp", "--k-service"], 2,
            K4_EXPECTED,
        )


if __name__ == "__main__":
    main()
