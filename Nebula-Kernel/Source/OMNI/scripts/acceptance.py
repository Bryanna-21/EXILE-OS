#!/usr/bin/env python3
"""Fail-closed B19 acceptance for the canonical Nebula x86-64 runtime image.

This gate proves the default CMake and standalone build entry points produce the
same ring-3 OMNI image, then boots every Batch 8 acceptance case on QEMU pc and
q35. It does not claim that hosted-only batches or ARM64 are hardware validated.
"""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys

REPO = Path(__file__).resolve().parents[4]
OMNI = REPO / "Nebula-Kernel" / "Source" / "OMNI"
BATCH8 = OMNI / "OMNI-Kernel-Batch-8"
BATCH11 = OMNI / "OMNI-Kernel-Batch-11"
TARGET = "x86_64-unknown-none"
CASES = (
    "base",
    "ring3",
    "preempt",
    "nebula-runtime",
    "nebula-spawn",
    "nebula-supervision",
    "nebula-graceful-stop",
    "nebula-multi-service",
    "ring3-fault",
    "trap-fault",
    "magic-fault",
    "cpu-fault",
    "native-init",
    "native-spawn",
    "native-supervision",
)


class AcceptanceError(RuntimeError):
    pass


def run(label: str, command: list[str], env: dict[str, str] | None = None) -> None:
    print(f"\n[B19] {label}", flush=True)
    print("[B19] $ " + " ".join(command), flush=True)
    result = subprocess.run(command, cwd=REPO, env=env, check=False)
    if result.returncode != 0:
        raise AcceptanceError(f"{label} failed with exit status {result.returncode}")


def require_tool(name: str) -> str:
    path = shutil.which(name)
    if path is None:
        raise AcceptanceError(f"required tool is missing from PATH: {name}")
    return path


def verify_elf64_x86_64(path: Path) -> None:
    try:
        header = path.read_bytes()[:20]
    except OSError as error:
        raise AcceptanceError(f"cannot read built image {path}: {error}") from error
    if len(header) < 20 or header[:4] != b"\x7fELF":
        raise AcceptanceError(f"{path} is not an ELF image")
    if header[4] != 2 or header[5] != 1:
        raise AcceptanceError(f"{path} is not a little-endian ELF64 image")
    machine = struct.unpack_from("<H", header, 18)[0]
    if machine != 62:
        raise AcceptanceError(f"{path} has ELF machine {machine}, expected x86-64 (62)")
    if path.stat().st_size == 0:
        raise AcceptanceError(f"{path} is empty")


def verify_build_info(path: Path, label: str, variant: str) -> None:
    if not path.is_file():
        raise AcceptanceError(f"{label} did not produce {path}")
    info = path.read_text(encoding="utf-8")
    first = info.splitlines()[0] if info.splitlines() else ""
    if f"variant={variant}" not in first or f"target={TARGET}" not in first:
        raise AcceptanceError(
            f"{label} did not use the required {variant}/{TARGET} configuration: {first!r}"
        )
    verify_elf64_x86_64(path.parent / "kernel.elf")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True, help="dedicated output directory")
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    summary = out / "b19-acceptance.txt"
    results: list[str] = []

    try:
        for tool in ("rustc", "gcc", "ld", "objcopy", "cmake", "python3"):
            require_tool(tool)
        if not (BATCH8 / "scripts" / "qemu_test.py").is_file():
            raise AcceptanceError("Batch 8 QEMU test runner is missing")
        if not (BATCH11 / "scripts" / "qemu_x86_q35.py").is_file():
            raise AcceptanceError("Batch 11 q35 QEMU wrapper is missing")

        target_libdir = subprocess.run(
            ["rustc", "--print", "target-libdir", "--target", TARGET],
            cwd=REPO,
            capture_output=True,
            text=True,
            check=False,
        )
        if target_libdir.returncode != 0:
            raise AcceptanceError(f"rustc cannot resolve target {TARGET}")
        core = list(Path(target_libdir.stdout.strip()).glob("libcore-*.rlib"))
        if not core:
            raise AcceptanceError(
                f"Rust target {TARGET} is not installed; install it with rustup target add {TARGET}"
            )

        build_env = os.environ.copy()
        build_env["OMNI_TARGET"] = TARGET
        build_env["OMNI8_TARGET"] = TARGET

        cmake_dir = out / "cmake-default"
        run("configure default CMake entry point", [
            "cmake", "-S", str(REPO), "-B", str(cmake_dir),
        ], build_env)
        cache = (cmake_dir / "CMakeCache.txt").read_text(encoding="utf-8")
        if "EXILE_ENABLE_LEGACY_SERENITY_BUILD" in cache:
            raise AcceptanceError("retired Serenity build option is still exposed by default CMake")
        run("build default CMake target", [
            "cmake", "--build", str(cmake_dir), "--parallel", "2",
        ], build_env)
        # The root CMake entry point deliberately names the canonical Nebula
        # build output directory; do not look for the retired cmake/omni path.
        cmake_out = cmake_dir / "nebula"
        verify_build_info(cmake_out / "build-info.txt", "default CMake build", "nebula-runtime")
        results.append("PASS default CMake -> canonical Nebula runtime ELF64")

        direct_out = out / "standalone"
        run("build through standalone OMNI entry point", [
            "bash", str(OMNI / "build.sh"), "--out", str(direct_out),
        ], build_env)
        verify_build_info(direct_out / "build-info.txt", "standalone Nebula build", "nebula-runtime")
        results.append("PASS standalone Nebula entry -> canonical runtime ELF64")

        env = build_env
        cases = ",".join(CASES)
        run("boot all acceptance cases on QEMU pc", [
            sys.executable, str(BATCH8 / "scripts" / "qemu_test.py"),
            "--cases", cases, "--out", str(out / "qemu-pc"),
        ], env)
        results.append("PASS QEMU pc: " + ", ".join(CASES))

        run("boot all acceptance cases on QEMU q35", [
            sys.executable, str(BATCH11 / "scripts" / "qemu_x86_q35.py"),
            "--cases", cases, "--out", str(out / "qemu-q35"),
        ], env)
        results.append("PASS QEMU q35: " + ", ".join(CASES))

        results.append("LIMITATION hosted-only batches remain hosted-only; ARM64 is not validated")
        results.append("LIMITATION B19 does not claim a complete all-batch production kernel or OS install image")
        summary.write_text("\n".join(results) + "\n", encoding="utf-8")
        print("\nB19 ACCEPTANCE PASS", flush=True)
        print(f"Acceptance record: {summary}", flush=True)
        return 0
    except (AcceptanceError, OSError, ValueError) as error:
        results.append("FAIL " + str(error))
        summary.write_text("\n".join(results) + "\n", encoding="utf-8")
        print(f"\nB19 ACCEPTANCE FAIL: {error}", file=sys.stderr, flush=True)
        print(f"Acceptance record: {summary}", file=sys.stderr, flush=True)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
