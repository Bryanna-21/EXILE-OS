#!/usr/bin/env python3
"""Host test runner for the B1/B2 suites."""

import os
import pathlib
import subprocess
import sys
import tempfile
import argparse

ROOT = pathlib.Path(__file__).resolve().parents[1]
SRC = ROOT / "src"

MODS = [
    ("range", "range.rs"),
    ("page_perms", "page_perms.rs"),
    ("frame_alloc", "frame_alloc.rs"),
    ("virt_addr", "virt_addr.rs"),
    ("heap", "heap.rs"),
    # E3 H2-backed FrameSource dependency.
    ("h2", "h2/mod.rs"),
    ("e3", "e3/mod.rs"),
]


def rust_source_path(path):
    resolved = path.resolve()
    if os.name == "nt" or sys.platform == "cygwin":
        result = subprocess.run(
            ["cygpath", "-m", str(resolved)],
            check=True,
            capture_output=True,
            text=True,
        )
        return result.stdout.strip()
    return resolved.as_posix()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--keep", metavar="DIR")
    args = parser.parse_args()

    if args.keep:
        build_dir = pathlib.Path(args.keep).resolve()
        build_dir.mkdir(parents=True, exist_ok=True)
    else:
        build_dir = pathlib.Path(tempfile.mkdtemp(prefix="euk-test-b-"))

    root = build_dir / "root.rs"
    with root.open("w", encoding="utf-8", newline="\n") as f:
        for name, relative in MODS:
            source = rust_source_path(SRC / relative)
            f.write(f'#[path = "{source}"] pub mod {name};\n')

    is_msys = sys.platform == "cygwin" or bool(os.environ.get("MSYSTEM"))
    exe = build_dir / (
        "euk-b-tests.exe" if is_msys or os.name == "nt"
        else "euk-b-tests"
    )

    command = ["rustc", "--edition=2021", "--test", "-A", "unused_attributes"]

    if is_msys:
        command.extend([
            "--target", "x86_64-pc-windows-gnu",
            "-C", "linker=C:/msys64/mingw64/bin/gcc.exe",
        ])

    command.extend([str(root), "-o", str(exe)])

    temp_dir = pathlib.Path("/c/msys64/tmp/euk-mission-b-gcc-tmp")
    temp_dir.mkdir(parents=True, exist_ok=True)

    env = dict(os.environ)
    env["TMP"] = r"C:\msys64\tmp\euk-mission-b-gcc-tmp"
    env["TEMP"] = r"C:\msys64\tmp\euk-mission-b-gcc-tmp"
    env["TMPDIR"] = "/c/msys64/tmp/euk-mission-b-gcc-tmp"
    env["RUST_MIN_STACK"] = "268435456"

    print("Building B1/B2 host tests...", flush=True)
    print(
        "Target:",
        "x86_64-pc-windows-gnu" if is_msys else "host",
        flush=True,
    )

    result = subprocess.run(command, env=env)
    if result.returncode:
        return result.returncode

    print("Running B1/B2 host tests...", flush=True)
    return subprocess.run([str(exe)], env=env).returncode


if __name__ == "__main__":
    sys.exit(main())
