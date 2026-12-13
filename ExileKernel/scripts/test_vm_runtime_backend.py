#!/usr/bin/env python3
"""Focused host tests and no_std compile check for the Phase 1 VM runtime."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def rust_path(path: Path) -> str:
    resolved = path.resolve()
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run(
            [cygpath, "-m", str(resolved)],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
    return resolved.as_posix()


modules = (
    ("frame_alloc", ROOT / "src/frame_alloc.rs"),
    ("h2", ROOT / "src/h2/mod.rs"),
    ("virt_addr", ROOT / "src/virt_addr.rs"),
    ("page_perms", ROOT / "src/page_perms.rs"),
    ("e3", ROOT / "src/e3/mod.rs"),
    ("e4", ROOT / "src/e4/mod.rs"),
    ("runtime", ROOT / "src/runtime/mod.rs"),
)
decls = "".join(
    f'#[path = "{rust_path(path)}"]\npub mod {name};\n'
    for name, path in modules
)

rustc = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")
if not rustc:
    raise SystemExit("rustc not found; activate the pinned Rust 1.91.1 toolchain")

with tempfile.TemporaryDirectory(prefix="euk-vm-runtime-") as temporary:
    build = Path(temporary)
    host_root = build / "vm_runtime_host_root.rs"
    host_root.write_text(
        "#![allow(unused_imports, unused_attributes)]\n" + decls,
        encoding="utf-8",
    )
    host_binary = build / ("vm-runtime-tests.exe" if os.name == "nt" else "vm-runtime-tests")
    print("== Compile Phase 1 VM runtime host test crate", flush=True)
    subprocess.run(
        [rustc, "--edition=2024", "--test", str(host_root), "-o", str(host_binary)],
        check=True,
    )

    listed = subprocess.run(
        [str(host_binary), "--list", "--format=terse"],
        check=True, capture_output=True, text=True,
    ).stdout.splitlines()
    required = (
        "runtime::address_space_activation::tests::",
        "runtime::frame_ownership::tests::",
        "runtime::smp_activation::tests::",
    )
    e3_count = sum(line.startswith("e3::vm::") for line in listed)
    if e3_count == 0:
        raise SystemExit("missing E3 VM unit tests; mapping/failure-injection suite is not compiled")
    print(f"  e3::vm::: {e3_count}", flush=True)
    for prefix in required:
        count = sum(line.startswith(prefix) for line in listed)
        if count == 0:
            raise SystemExit("missing VM runtime test group: " + prefix)
        print(f"  {prefix}: {count}", flush=True)

    print("== Run E3 page-table VM host tests", flush=True)
    subprocess.run(
        [str(host_binary), "e3::", "--test-threads=1"],
        check=True,
        env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
    )

    print("== Run Phase 1 VM runtime tests", flush=True)
    subprocess.run(
        [str(host_binary), "runtime::", "--test-threads=1"],
        check=True,
        env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
    )

    nostd_root = build / "vm_runtime_nostd_root.rs"
    nostd_root.write_text(
        "#![no_std]\n#![allow(dead_code, unused_imports, unused_attributes)]\n" + decls,
        encoding="utf-8",
    )
    print("== Compile Phase 1 VM runtime no_std crate (-D warnings)", flush=True)
    subprocess.run(
        [
            rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
            "-D", "warnings", str(nostd_root), "-o", str(build / "vm-runtime.rmeta"),
        ],
        check=True,
    )

print("Phase 1 VM runtime host tests and no_std check passed.", flush=True)
