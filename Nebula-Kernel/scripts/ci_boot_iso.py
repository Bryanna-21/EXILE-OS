#!/usr/bin/env python3
"""Boot the exact kernel ISO artifact and compare its serial transcript to a checked-in oracle."""
from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import re
import shutil
import subprocess
from pathlib import Path


REPO = Path(__file__).resolve().parents[2]
BATCH8 = REPO / "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8"
PANIC = re.compile(r"(?i)(kernel panic|panicked at|OMNI8 PANIC|triple fault|double fault|\bBUG:)")


def load_qemu_matcher():
    path = BATCH8 / "scripts/qemu_test.py"
    spec = importlib.util.spec_from_file_location("exile_qemu_matcher", path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load serial matcher: {path}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--expected", required=True, type=Path)
    parser.add_argument("--timeout", type=int, default=60)
    args = parser.parse_args()

    qemu = shutil.which("qemu-system-x86_64")
    if qemu is None:
        raise SystemExit("required QEMU executable is missing; boot test was not run")
    iso = args.iso.resolve()
    expected = args.expected.resolve()
    if not iso.is_file() or iso.stat().st_size == 0:
        raise SystemExit(f"kernel ISO is missing or empty: {iso}")
    if not expected.is_file():
        raise SystemExit(f"serial oracle is missing: {expected}")

    args.out.mkdir(parents=True, exist_ok=True)
    serial = args.out / "serial.log"
    command = [
        qemu, "-machine", "pc", "-accel", "tcg", "-cpu", "qemu64", "-m", "128M",
        "-cdrom", str(iso), "-boot", "d", "-display", "none",
        "-serial", "file:" + str(serial), "-monitor", "none", "-no-reboot",
        "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
    ]
    try:
        result = subprocess.run(command, timeout=args.timeout, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        returncode = result.returncode
    except subprocess.TimeoutExpired:
        returncode = "timeout"

    transcript = serial.read_text(encoding="utf-8", errors="replace") if serial.exists() else ""
    matcher = load_qemu_matcher()
    problems = matcher.compare(transcript, expected.read_text(encoding="utf-8"))
    if returncode != 33:
        problems.insert(0, f"QEMU isa-debug-exit status was {returncode!r}, expected 33")
    if PANIC.search(transcript):
        problems.append("panic/fatal marker found in serial transcript")

    report = {
        "iso": str(iso),
        "iso_sha256": hashlib.sha256(iso.read_bytes()).hexdigest(),
        "qemu": qemu,
        "returncode": returncode,
        "expected": str(expected),
        "problems": problems,
        "status": "passed" if not problems else "failed",
    }
    (args.out / "boot-report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0 if not problems else 1


if __name__ == "__main__":
    raise SystemExit(main())
