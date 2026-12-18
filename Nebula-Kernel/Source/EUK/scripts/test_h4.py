#!/usr/bin/env python3
"""Compile and execute H4 against the actual H2, H3 and E3 production modules."""
import os
import pathlib
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
BUILD = pathlib.Path(os.environ.get("EUK_H4_TEST_BUILD", ROOT / "build" / "h4-host")).resolve()
BUILD.mkdir(parents=True, exist_ok=True)
rustc = os.environ.get("EUK_HOST_RUSTC", "rustc")
version = subprocess.check_output([rustc, "--version"], text=True).strip()
if not version.startswith("rustc 1.91.1 ") and os.environ.get("EUK_ALLOW_UNPINNED_RUSTC") != "1":
    raise SystemExit(f"H4 requires pinned rustc 1.91.1; found {version}")

def path_literal(path: pathlib.Path) -> str:
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run([cygpath, "-m", str(path.resolve())],
                              check=True, capture_output=True, text=True).stdout.strip()
    return path.resolve().as_posix()

modules = {
    "frame_alloc": "src/frame_alloc.rs",
    "page_perms": "src/page_perms.rs",
    "virt_addr": "src/virt_addr.rs",
    "h2": "src/h2/mod.rs",
    "h3": "src/h3/mod.rs",
    "e3": "src/e3/mod.rs",
    "h4": "src/h4/mod.rs",
}
declarations = "#![allow(dead_code)]\n" + "".join(
    f'#[path = "{path_literal(ROOT / relative)}"]\npub mod {name};\n'
    for name, relative in modules.items()
)
harness = BUILD / "h4_host_root.rs"
harness.write_text(declarations + chr(10) + 'fn main() { h4::tests::run_all(); println!("H4 ownership integration tests passed"); }' + chr(10), encoding="utf-8")
binary = BUILD / ("h4-tests.exe" if os.name == "nt" else "h4-tests")
print(f"== H4 production integration host tests ({version})", flush=True)
subprocess.run([rustc, "--edition=2024", "--cfg", "euk_h4_test",
                str(harness), "-o", str(binary)], check=True)
subprocess.run([str(binary)], check=True)
print("H4 HOST + E3/H2/H3 OWNERSHIP TESTS PASSED", flush=True)
