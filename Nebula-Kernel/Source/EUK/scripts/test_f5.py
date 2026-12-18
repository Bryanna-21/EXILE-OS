#!/usr/bin/env python3
"""EUK Mission F (F1-F5) complete host suite.

Runs every E3/F3/H2/F4/F5 host test in one harness, verifies that each test group is
really present, compiles the same modules `#![no_std]` with `-D warnings`, and runs the
Mission F static checks. It needs no bare-metal target, QEMU or hardware, and it is
NOT evidence of any of them: these are host-model tests and compile checks only.
"""
import os
import pathlib
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
STACK = str(64 * 1024 * 1024)


def rust_path(path: pathlib.Path) -> str:
    resolved = path.resolve()
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run([cygpath, "-m", str(resolved)], check=True,
                              capture_output=True, text=True).stdout.strip()
    return resolved.as_posix()


modules = (
    ("frame_alloc", ROOT / "src" / "frame_alloc.rs"),
    ("virt_addr", ROOT / "src" / "virt_addr.rs"),
    ("page_perms", ROOT / "src" / "page_perms.rs"),
    ("h2", ROOT / "src" / "h2" / "mod.rs"),
    ("e3", ROOT / "src" / "e3" / "mod.rs"),
    ("e4", ROOT / "src" / "e4" / "mod.rs"),
)
rustc = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")
if not rustc:
    raise SystemExit("rustc not found; activate the pinned Rust 1.91.1 toolchain")
version = subprocess.run([rustc, "--version"], check=True, capture_output=True, text=True).stdout.strip()
print(f"rustc: {version}", flush=True)

build = pathlib.Path(os.environ.get("EUK_TEST_BUILD", ROOT / "build" / "f5-focused"))
build.mkdir(parents=True, exist_ok=True)
exe = build / ("f5-tests.exe" if os.name == "nt" else "f5-tests")
host_root = build / "f5_host_root.rs"
host_root.write_text(
    "#![allow(unused_imports, unused_attributes)]\n"
    + "".join(
        ("#[allow(dead_code)]\n" if n == "frame_alloc" else "")  # see the no_std note below
        + f'#[path = "{rust_path(p)}"]\npub mod {n};\n'
        for n, p in modules
    ),
    encoding="utf-8",
)
print("== Compile Mission F host test binary", flush=True)
subprocess.run([rustc, "--edition=2024", "--test", str(host_root), "-o", str(exe)], check=True)

env = {**os.environ, "RUST_MIN_STACK": STACK}
listed = subprocess.run([str(exe), "--list", "--format=terse"], check=True,
                        capture_output=True, text=True, env=env).stdout.splitlines()
groups = (
    ("e3 map/unmap/protect core", "e3::vm::"),
    ("F3 hw_selftest", "e3::vm::mission_f::tests::hw_selftest::"),
    ("F3 integration", "e3::vm::mission_f::tests::integration::"),
    ("F3 fault_inject", "e3::vm::mission_f::fault_inject::tests::"),
    ("F3 inactive_root_tlb", "e3::vm::mission_f::inactive_tlb::tests::"),
    ("F3 hardware_backend", "e3::vm::mission_f::tests::hardware::"),
    ("F3 huge_page", "e3::vm::mission_f::tests::huge_page::"),
    ("F3 table_store", "e3::vm::mission_f::tests::table_store::"),
    ("F3 unmap", "e3::vm::mission_f::tests::unmap::"),
    ("F3 map", "e3::vm::mission_f::tests::map::"),
    ("F3 protect", "e3::vm::mission_f::tests::protect::"),
    ("F3 sweep_model", "e3::vm::mission_f::tests::sweep_model::"),
    ("F5 huge_model", "e3::vm::mission_f::tests::huge_model::"),
    ("F3 root_policy", "e3::vm::mission_f::tests::root_policy::"),
    ("F5 h2_frame_source", "e3::vm::h2_frame_source::tests::"),
    ("F5 h2_provider", "e3::vm::h2_provider::tests::"),
    ("H2", "h2::"),
    ("F4 integration", "e4::tests::"),
    ("F4 fault sweep", "e4::tests::hardware_model::"),
    ("F4 region_policy", "e4::region_policy::tests::"),
    ("F4 tlb", "e4::tlb::tests::"),
    ("F4 activation", "e4::activation::tests::"),
    ("F4 fault", "e4::fault::tests::"),
)
print("== Verify every test group is present", flush=True)
for label, prefix in groups:
    count = sum(line.startswith(prefix) for line in listed)
    if count == 0:
        raise SystemExit(f"test group '{label}' ({prefix}) ran no tests")
    print(f"  {label}: {count}", flush=True)
print(f"  total listed: {len([l for l in listed if l.endswith(': test')])}", flush=True)

print("== Run every Mission F host test", flush=True)
subprocess.run([str(exe), "--test-threads=1"], check=True, env=env)

print("== no_std compile check (-D warnings)", flush=True)
nostd_root = build / "f5_nostd_root.rs"
nostd_root.write_text(
    "#![no_std]\n#![deny(warnings)]\n"
    + "".join(
        ("#[allow(unused_attributes)]\n" if n == "virt_addr" else "")
        # frame_alloc's crate-private handoff APIs are consumed only by phys_handoff,
        # which this harness does not include (kernel.rs allows dead_code the same way).
        + ("#[allow(dead_code)]\n" if n == "frame_alloc" else "")
        + f'#[path = "{rust_path(p)}"]\npub mod {n};\n'
        for n, p in modules
    ),
    encoding="utf-8",
)
subprocess.run([rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata", "-D", "warnings",
                str(nostd_root), "-o", str(build / "f5_nostd.rmeta")], check=True)

for title, script in (("Mission F static check", "mission_f_check.py"),
                      ("F4 static guards", "test_f4_guards.py"),
                      ("F3 build-configuration guards", "test_f3_config.py")):
    print(f"== {title}", flush=True)
    subprocess.run([sys.executable, str(ROOT / "scripts" / script)], check=True)
print("EUK Mission F host suite, no_std check and static checks passed "
      "(host/compile level only; QEMU and hardware are separate).")
