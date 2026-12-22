#!/usr/bin/env python3
"""Compile and run the actual U2 unit tests against repository source modules."""
from pathlib import Path
import os
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
rustc = os.environ.get("EUK_HOST_RUSTC", "rustc")

modules = [
    ("frame_alloc", SRC / "frame_alloc.rs"),
    ("h2", SRC / "h2" / "mod.rs"),
    ("address_space", SRC / "d5" / "address_space.rs"),
    ("d5_nebula_adapter", SRC / "d5" / "nebula_adapter.rs"),
    ("range", SRC / "range.rs"),
    ("virt_addr", SRC / "virt_addr.rs"),
    ("page_perms", SRC / "page_perms.rs"),
]

def path_module(name, path):
    return f'#[path = r#"{path}"#] pub mod {name};\n'

with tempfile.TemporaryDirectory(prefix="euk-u2-") as temp:
    temp = Path(temp)
    root = temp / "u2_test_root.rs"
    binary = temp / "u2-tests"

    # virt_addr.rs is a kernel module, not a crate root. Its crate-level
    # no_std attribute is already supplied by kernel.rs in production; this
    # is invalid when this host harness imports the file as a submodule.
    virt_addr_source = (SRC / "virt_addr.rs").read_text(encoding="utf-8")
    marker = "#![no_std]"
    if virt_addr_source.count(marker) != 1:
        raise SystemExit("virt_addr.rs no_std crate attribute changed; review U2 host harness")
    host_virt_addr = temp / "virt_addr_host.rs"
    host_virt_addr.write_text(virt_addr_source.replace(marker, "", 1), encoding="utf-8")

    source = "#![allow(dead_code)]\n"
    for name, path in modules:
        if name == "virt_addr":
            path = host_virt_addr
        source += path_module(name, path)

    source += "pub use address_space as d5_address_space;\npub use h2::nebula_memory_contract;\n"
    source += "pub mod e3 { pub mod vm {\n"
    for name in ("geometry", "guard", "tlb", "x86_64"):
        source += path_module(name, SRC / "e3" / "vm" / f"{name}.rs")
    source += "} }\n"
    source += path_module("u2", SRC / "u2" / "mod.rs")

    root.write_text(source, encoding="utf-8")
    subprocess.run(
        [rustc, "--edition=2024", "--test", "-D", "warnings",
         str(root), "-o", str(binary)],
        check=True,
    )
    subprocess.run([str(binary), "--test-threads=1"], check=True)

print("U2 host test suite passed.")
