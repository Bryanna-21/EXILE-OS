#!/usr/bin/env python3
"""Focused EUK F4 host tests and no_std compile check (excludes unrelated mission suites)."""
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]


def rust_path(path: pathlib.Path) -> str:
    resolved = path.resolve()
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run(
            [cygpath, "-m", str(resolved)],
            check=True, capture_output=True, text=True
        ).stdout.strip()
    return resolved.as_posix()


modules = (
    ("frame_alloc", ROOT / "src" / "frame_alloc.rs"),
    ("h2", ROOT / "src" / "h2" / "mod.rs"),
    ("virt_addr", ROOT / "src" / "virt_addr.rs"),
    ("page_perms", ROOT / "src" / "page_perms.rs"),
    ("e3", ROOT / "src" / "e3" / "mod.rs"),
    ("e4", ROOT / "src" / "e4" / "mod.rs"),
    ("runtime", ROOT / "src" / "runtime" / "mod.rs"),
)
decls = "".join(
    f'#[path = "{rust_path(path)}"]\npub mod {name};\n'
    for name, path in modules
)

rustc = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")
if not rustc:
    raise SystemExit("rustc not found; activate the pinned Rust 1.91.1 toolchain")

build = pathlib.Path(os.environ.get("EUK_TEST_BUILD", ROOT / "build" / "f4-focused"))
build.mkdir(parents=True, exist_ok=True)
exe = build / ("f4-tests.exe" if os.name == "nt" else "f4-tests")
host_root = build / "f4_host_root.rs"
host_root.write_text(
    "#![allow(unused_imports, unused_attributes)]\n" + decls,
    encoding="utf-8",
)

print("== Compile focused F4 host test binary", flush=True)
subprocess.run(
    [rustc, "--edition=2024", "--test", str(host_root), "-o", str(exe)],
    check=True,
)

print("== Verify every F4 test group is present", flush=True)
listed = subprocess.run(
    [str(exe), "--list", "--format=terse"],
    check=True, capture_output=True, text=True,
    env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
).stdout.splitlines()

groups = (
    ("integration", "e4::tests::"),
    ("fault_sweep", "e4::tests::hardware_model::"),
    ("canonical", "e4::canonical::tests::"),
    ("permissions", "e4::permissions::tests::"),
    ("identity", "e4::identity::tests::"),
    ("lifecycle", "e4::lifecycle::tests::"),
    ("region", "e4::region::tests::"),
    ("region_tree", "e4::region_tree::tests::"),
    ("region_ops", "e4::region_ops::tests::"),
    ("region_policy", "e4::region_policy::tests::"),
    ("guard", "e4::guard::tests::"),
    ("page_table_entry", "e4::page_table_entry::tests::"),
    ("tlb", "e4::tlb::tests::"),
    ("tlb_generation", "e4::tlb_generation::tests::"),
    ("fault_context", "e4::fault_context::tests::"),
    ("fault", "e4::fault::tests::"),
    ("activation", "e4::activation::tests::"),
    ("runtime_activation", "runtime::address_space_activation::tests::"),
    ("runtime_ownership", "runtime::frame_ownership::tests::"),
)
for label, prefix in groups:
    count = sum(line.startswith(prefix) for line in listed)
    if count == 0:
        raise SystemExit(f"F4 test group '{label}' is missing")
    print(f"  {label}: {count}", flush=True)

print("== Run F4 tests only", flush=True)
subprocess.run(
    [str(exe), "e4::", "--test-threads=1"],
    check=True,
    env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
)

print("== Run Phase 1 runtime integration tests", flush=True)
subprocess.run(
    [str(exe), "runtime::", "--test-threads=1"],
    check=True,
    env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
)

print("== F4 no_std compile check (-D warnings)", flush=True)
nostd_root = build / "f4_nostd_root.rs"
nostd_decls = "".join(
    ("#[allow(unused_attributes)]\n" if name == "virt_addr" else "")
    + ("#[allow(dead_code)]\n" if name == "frame_alloc" else "")
    + f'#[path = "{rust_path(path)}"]\npub mod {name};\n'
    for name, path in modules
)
nostd_root.write_text(
    "#![no_std]\n#![deny(warnings)]\n" + nostd_decls,
    encoding="utf-8",
)
subprocess.run(
    [
        rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
        "-D", "warnings", str(nostd_root), "-o", str(build / "f4_nostd.rmeta"),
    ],
    check=True,
)

print("== F4 static guards", flush=True)
subprocess.run(
    [sys.executable, str(ROOT / "scripts" / "test_f4_guards.py")],
    check=True,
)
print("EUK F4 focused tests and no_std checks passed.", flush=True)
