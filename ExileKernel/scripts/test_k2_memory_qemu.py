#!/usr/bin/env python3
"""K2-MEM QEMU evidence: unchanged default boot, live U2/U3 path, and protection faults."""
from pathlib import Path
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "scripts" / "build.py"
QEMU = shutil.which(os.environ.get("EUK_QEMU", "qemu-system-x86_64"))
GRUB = shutil.which(os.environ.get("EUK_GRUB", "grub-mkrescue"))


def run(cmd, **kwargs):
    print("+", " ".join(map(str, cmd)), flush=True)
    return subprocess.run(cmd, check=True, **kwargs)


def image(work, name, flags):
    out = work / name
    out.mkdir()
    run([sys.executable, str(BUILD), "--output", str(out), "--test-exit", *flags])
    elf = out / "euk.elf"
    iso_root = out / "iso-root" / "boot" / "grub"
    iso_root.mkdir(parents=True)
    shutil.copy2(elf, iso_root.parent / "euk.elf")
    (iso_root / "grub.cfg").write_text(
        'set timeout=0\nset default=0\nmenuentry "EUK K2-MEM" {\n'
        '  multiboot /boot/euk.elf\n  boot\n}\n', encoding="utf-8")
    iso = out / "euk.iso"
    run([GRUB, "-o", str(iso), str(out / "iso-root")], stdout=subprocess.DEVNULL)
    return iso, out / "serial.log"


def boot(iso, log, expected, required):
    cmd = [QEMU, "-machine", "q35", "-accel", "tcg", "-cpu", "qemu64", "-m", "256M",
           "-cdrom", str(iso), "-boot", "d", "-display", "none", "-serial", "file:" + str(log),
           "-monitor", "none", "-no-reboot", "-device",
           "isa-debug-exit,iobase=0xf4,iosize=0x04"]
    try:
        result = subprocess.run(cmd, timeout=45, stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL)
        code = result.returncode
    except subprocess.TimeoutExpired:
        code = "timeout"
    transcript = log.read_text(encoding="utf-8", errors="replace") if log.exists() else ""
    if expected is not None and code != expected:
        raise SystemExit(f"QEMU expected exit {expected}, got {code}; log={transcript[-3000:]}")
    if expected is None and (code in (33, "timeout") or "EUK BOOT_OK" in transcript):
        raise SystemExit(f"QEMU fault probe did not terminate as a fault: exit={code}; log={transcript[-3000:]}")
    for token in required:
        if token not in transcript:
            raise SystemExit(f"QEMU log missing {token!r}; log={transcript[-3000:]}")
    print(f"PASS {iso.parent.name}: exit={code}; " + ", ".join(required), flush=True)


def verify_selftest_stack_profile():
    build_source = BUILD.read_text(encoding="utf-8")
    entry_source = (ROOT / "src" / "arch" / "x86_64" / "entry.S").read_text(encoding="utf-8")
    if "(['-DEUK_VM_SELFTEST'] if a.vm_selftest else [])" not in build_source:
        raise SystemExit("VM self-test must select its stack profile only when --vm-selftest is enabled")
    if "#ifdef EUK_VM_SELFTEST" not in entry_source or "stack: .skip 262144" not in entry_source:
        raise SystemExit("VM self-test stack profile is missing")
    if "stack: .skip 65536" not in entry_source:
        raise SystemExit("default boot stack profile must remain 64 KiB")


def verify_selftest_stack_profile():
    build_source = BUILD.read_text(encoding="utf-8")
    entry_source = (ROOT / "src" / "arch" / "x86_64" / "entry.S").read_text(encoding="utf-8")
    if "(['-DEUK_VM_SELFTEST'] if a.vm_selftest else [])" not in build_source:
        raise SystemExit("VM self-test must select its stack profile only when --vm-selftest is enabled")
    if "#ifdef EUK_VM_SELFTEST" not in entry_source or "stack: .skip 262144" not in entry_source:
        raise SystemExit("VM self-test stack profile is missing")
    if "stack: .skip 65536" not in entry_source:
        raise SystemExit("default boot stack profile must remain 64 KiB")


def main():
    verify_selftest_stack_profile()
    verify_selftest_stack_profile()
    if not QEMU or not GRUB:
        raise SystemExit("QEMU and grub-mkrescue are required; this workflow must not silently skip")
    with tempfile.TemporaryDirectory(prefix="euk-k2-mem-") as td:
        work = Path(td)
        iso, log = image(work, "default", [])
        boot(iso, log, 33, ["EUK BOOT_OK"])

        # Exercise E3's real page-table backend and H1 allocator on physical QEMU
        # frames. The root remains inactive and TLB invalidations are recorded only.
        iso, log = image(work, "e3-inactive-vm", ["--vm-selftest"])
        boot(iso, log, 33, [
            "EUK VM: selftest start",
            "EUK VM STAGE root ok",
            "EUK VM STAGE map-4k ok",
            "EUK VM STAGE map-2m ok",
            "EUK VM STAGE unmap ok",
            "EUK VM STAGE protect ok",
            "EUK VM STAGE policy ok",
            "EUK VM STAGE owned-frames ok",
            "EUK VM STAGE teardown ok",
            "EUK VM STAGE injected-failures ok",
            "EUK VM STAGE fault-sweep ok",
            "EUK VM: CR3 unchanged",
            "EUK VM OK checks=",
        ])

        iso, log = image(work, "u3-live", ["--high-half", "--u3"])
        boot(iso, log, 33, ["EUK: U2 active state verified", "EUK: U3 selftest ok"])

        faults = [
            ("text-write", "text_write", "U2 fault probe text_write"),
            ("rodata-write", "rodata_write", "U2 fault probe rodata_write"),
            ("data-exec", "data_exec", "U2 fault probe data_exec"),
            ("u2-stack-guard", "stack_guard", "U2 fault probe stack_guard"),
            ("u3-stack-guard", "u3_overflow", "U3 fault probe u3_overflow"),
        ]
        for name, fault, marker in faults:
            iso, log = image(work, name, ["--high-half", "--u3", "--hh-fault", fault])
            boot(iso, log, None, [marker])


if __name__ == "__main__":
    main()
