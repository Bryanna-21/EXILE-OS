#!/usr/bin/env python3
"""Compile and run the actual U2 unit tests against repository source modules."""
from pathlib import Path
import os
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
rustc = os.environ.get("EUK_HOST_RUSTC", "rustc")

with tempfile.TemporaryDirectory(prefix="euk-u2-") as temp:
    temp = Path(temp)
    # virt_addr.rs is also compiled as a crate root in other workflows. When
    # included by path as a child module, its crate-level #![no_std] is invalid;
    # remove only that crate attribute from a temporary test copy.
    virt_addr_host = temp / "virt_addr_host.rs"
    virt_addr_text = (SRC / "virt_addr.rs").read_text(encoding="utf-8-sig")
    virt_addr_text = "\n".join(
        line for line in virt_addr_text.splitlines()
        if line.strip() != "#![no_std]"
    ) + "\n"
    virt_addr_host.write_text(virt_addr_text, encoding="utf-8")

    modules = [
        ("frame_alloc", SRC / "frame_alloc.rs"),
        ("h2", SRC / "h2" / "mod.rs"),
        ("d5_address_space", SRC / "d5" / "address_space.rs"),
        ("range", SRC / "range.rs"),
        ("virt_addr", virt_addr_host),
        ("page_perms", SRC / "page_perms.rs"),
    ]

    def path_module(name, path):
        return f'#[path = r#"{path}"#] pub mod {name};\n'

    source = "#![allow(dead_code)]\n"
    for name, path in modules:
        source += path_module(name, path)

    source += "pub mod e3 { pub mod vm {\n"
    for name in ("geometry", "guard", "tlb", "x86_64"):
        source += path_module(name, SRC / "e3" / "vm" / f"{name}.rs")
    source += "} }\n"
    source += path_module("u2", SRC / "u2" / "mod.rs")

    root = temp / "u2_test_root.rs"
    binary = temp / "u2-tests"
    root.write_text(source, encoding="utf-8")
    subprocess.run(
        [rustc, "--edition=2024", "--test", "-D", "warnings",
         str(root), "-o", str(binary)],
        check=True,
    )
    subprocess.run([str(binary), "--test-threads=1"], check=True)

print("U2 host test suite passed.")
