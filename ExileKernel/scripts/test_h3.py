#!/usr/bin/env python3
"""Compile and execute the real H1/H2/H3 source; also enforce a warnings-denied no_std build."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
rustc = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")
if not rustc:
    raise SystemExit("rustc not found; activate the pinned Rust 1.91.1 toolchain")

def rust_path(path: Path) -> str:
    resolved = path.resolve()
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run(
            [cygpath, "-m", str(resolved)],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
    return resolved.as_posix()

declarations = (
    f'#[path = r#"{rust_path(ROOT / "src" / "frame_alloc.rs")}"#] pub mod frame_alloc;\n'
    f'#[path = r#"{rust_path(ROOT / "src" / "h2" / "mod.rs")}"#] pub mod h2;\n'
    f'#[path = r#"{rust_path(ROOT / "src" / "h3" / "mod.rs")}"#] pub mod h3;\n'
)

with tempfile.TemporaryDirectory(prefix="euk-h3-") as td:
    build = Path(td)
    host_root = build / "h3_host_root.rs"
    host_root.write_text("#![allow(dead_code)]\n" + declarations, encoding="utf-8")
    binary = build / ("h3-tests.exe" if os.name == "nt" else "h3-tests")

    print("== Compile H1/H2/H3 host test binary", flush=True)
    subprocess.run(
        [rustc, "--edition=2024", "--test", "-D", "warnings",
         str(host_root), "-o", str(binary)],
        check=True,
    )

    listed = subprocess.run(
        [str(binary), "--list", "--format=terse"],
        check=True, capture_output=True, text=True,
    ).stdout.splitlines()
    h2_count = sum(line.startswith("h2::") for line in listed)
    h3_count = sum(line.startswith("h3::tests::") for line in listed)
    if h2_count == 0 or h3_count < 18:
        raise SystemExit(f"test inventory incomplete: H2={h2_count}, H3={h3_count}")
    print(f"  H2 tests: {h2_count}; H3 tests: {h3_count}", flush=True)

    subprocess.run(
        [str(binary), "--test-threads=1"],
        check=True,
        env={**os.environ, "RUST_MIN_STACK": str(16 * 1024 * 1024)},
    )

    print("== H1/H2/H3 no_std compile check (-D warnings)", flush=True)
    nostd_root = build / "h3_nostd_root.rs"
    nostd_declarations = declarations + (
        f'#[path = r#"{rust_path(ROOT / "src" / "bootinfo.rs")}"#] pub mod bootinfo;\n'
        f'#[path = r#"{rust_path(ROOT / "src" / "memory.rs")}"#] pub mod memory;\n'
        f'#[path = r#"{rust_path(ROOT / "src" / "range.rs")}"#] pub mod range;\n'
        f'#[path = r#"{rust_path(ROOT / "src" / "reserve.rs")}"#] pub mod reserve;\n'
        f'#[path = r#"{rust_path(ROOT / "src" / "memmap_norm.rs")}"#] pub mod memmap_norm;\n'
        f'#[path = r#"{rust_path(ROOT / "src" / "early_alloc.rs")}"#] pub mod early_alloc;\n'
        f'#[path = r#"{rust_path(ROOT / "src" / "phys_handoff.rs")}"#] pub mod phys_handoff;\n'
    )
    nostd_root.write_text(
        "#![no_std]\n#![deny(warnings)]\n" + nostd_declarations,
        encoding="utf-8",
    )
    subprocess.run(
        [rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
         "-D", "warnings", str(nostd_root), "-o", str(build / "h3_nostd.rmeta")],
        check=True,
    )

print("H3 HOST TESTS AND warnings-denied no_std COMPILE CHECK PASSED")
