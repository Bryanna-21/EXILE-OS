#!/usr/bin/env python3
"""Compile the real H1/H2/H3/E3/H4 dependency closure as no_std with warnings denied."""
import pathlib
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
RUSTC = __import__("os").environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")
if RUSTC is None:
    raise SystemExit("rustc not found")

def rust_path(path: pathlib.Path) -> str:
    return str(path).replace("\\", "\\\\").replace('"', '\\"')

modules = (
    "bootinfo", "memory", "frame_alloc", "page_perms", "virt_addr",
    "range", "reserve", "memmap_norm", "early_alloc", "phys_handoff",
    "h2", "h3", "e3", "h4",
)

def module_path(name: str) -> pathlib.Path:
    path = ROOT / "src" / name
    return path / "mod.rs" if name in {"h2", "h3", "e3", "h4"} else path.with_suffix(".rs")

declarations = "".join(
    f'#[path = r#"{rust_path(module_path(name))}"#] pub mod {name};\n'
    for name in modules
)
with tempfile.TemporaryDirectory(prefix="euk-h4-nostd-") as temp:
    temp_path = pathlib.Path(temp)
    source = temp_path / "h4_nostd.rs"
    output = temp_path / "h4_nostd.rmeta"
    # virt_addr.rs is a legacy standalone no_std crate root reused as a module here.
    # Its inner attribute is redundant in this no_std harness; keep every other warning denied.
    source.write_text(
        "#![no_std]\n#![deny(warnings)]\n#![allow(unused_attributes)]\n" + declarations,
        encoding="utf-8",
    )
    subprocess.run([
        RUSTC, "--edition=2024", "--target", "x86_64-unknown-none",
        "--crate-type", "lib", "--emit", "metadata", "-D", "warnings",
        "--cfg", "euk_h4", str(source), "-o", str(output),
    ], check=True)
print("H1/H2/H3/E3/H4 no_std dependency closure passed with warnings denied")
