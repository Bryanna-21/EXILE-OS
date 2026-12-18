#!/usr/bin/env python3
"""Focused host tests for the B1/B2 physical and virtual memory modules."""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
MODULES = (
    ("range", "range.rs"),
    ("page_perms", "page_perms.rs"),
    ("frame_alloc", "frame_alloc.rs"),
    ("virt_addr", "virt_addr.rs"),
    ("heap", "heap.rs"),
    # E3's H2-backed FrameSource is part of the production VM module graph.
    ("h2", "h2/mod.rs"),
    ("e3", "e3/mod.rs"),
)


def rust_path(path: Path) -> str:
    resolved = path.resolve()
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run(
            [cygpath, "-m", str(resolved)],
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip()
    return resolved.as_posix()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--keep", metavar="DIR")
    args = parser.parse_args()

    if args.keep:
        build_dir = Path(args.keep).resolve()
        build_dir.mkdir(parents=True, exist_ok=True)
    else:
        build_dir = Path(tempfile.mkdtemp(prefix="euk-test-b-"))

    declarations = []
    for name, relative in MODULES:
        source = SRC / relative
        if not source.is_file():
            raise SystemExit(f"Missing B-series source: {source}")
        declarations.append(
            f'#[path = "{rust_path(source)}"]\npub mod {name};\n'
        )

    root = build_dir / "root.rs"
    root.write_text("".join(declarations), encoding="utf-8", newline="\n")

    is_msys = sys.platform == "cygwin" or bool(os.environ.get("MSYSTEM"))
    is_windows = os.name == "nt" or is_msys
    executable = build_dir / ("euk-b-tests.exe" if is_windows else "euk-b-tests")
    rustc = os.environ.get("EUK_HOST_RUSTC", "rustc")
    command = [rustc, "--edition=2024", "--test", "-A", "unused_attributes"]

    if is_msys:
        command.extend([
            "--target", "x86_64-pc-windows-gnu",
            "-C", "linker=C:/msys64/mingw64/bin/gcc.exe",
        ])

    command.extend([str(root), "-o", str(executable)])

    temp_dir = build_dir / "tmp"
    temp_dir.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    if is_msys and shutil.which("cygpath"):
        win_temp = subprocess.run(
            ["cygpath", "-w", str(temp_dir.resolve())],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
        env["TMP"] = env["TEMP"] = win_temp
        env["TMPDIR"] = temp_dir.resolve().as_posix()
    else:
        env["TMP"] = env["TEMP"] = env["TMPDIR"] = str(temp_dir.resolve())
    env["RUST_MIN_STACK"] = "268435456"

    print("Building B1/B2 host tests...", flush=True)
    print("Target:", "x86_64-pc-windows-gnu" if is_msys else "host", flush=True)
    subprocess.run(command, env=env, check=True)

    print("Running B1/B2 host tests...", flush=True)
    subprocess.run([str(executable), "--test-threads=1"], env=env, check=True)
    print("B1/B2 HOST TESTS PASSED", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
