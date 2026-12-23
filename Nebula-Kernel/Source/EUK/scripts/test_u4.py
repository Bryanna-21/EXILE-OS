#!/usr/bin/env python3
"""Compile and run the U4 unit tests against the real repository modules (H1 frame allocator,
H2 ownership, D5 address-space interfaces, kstack pool, U2 mapping/transaction code), with a
minimum-count guard, then check that U4 compiles as part of the freestanding kernel image."""
import os, re, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
MIN_TESTS = 30
rustc = os.environ.get("EUK_HOST_RUSTC", "rustc")

modules = [
    ("nebula_interrupt_contract", ROOT.parents[2] / "Nebula-Kernel" / "Core" / "Interrupts" / "src" / "lib.rs"),
    ("frame_alloc", SRC / "frame_alloc.rs"),
    ("h2", SRC / "h2" / "mod.rs"),
    ("address_space", SRC / "d5" / "address_space.rs"),
    ("d5_nebula_adapter", SRC / "d5" / "nebula_adapter.rs"),
    ("range", SRC / "range.rs"),
    ("virt_addr", SRC / "virt_addr.rs"),
    ("page_perms", SRC / "page_perms.rs"),
    ("kstack", SRC / "kstack.rs"),
]

def path_module(name, path):
    return f'#[path = r#"{path}"#] pub mod {name};\n'

source = "#![allow(dead_code, unused_attributes)]\n"
for name, path in modules:
    source += path_module(name, path)
source += "pub use h2::nebula_memory_contract;\npub use address_space as d5_address_space;\n"
source += "pub mod e3 { pub mod vm {\n"
for name in ("geometry", "guard", "tlb", "x86_64"):
    source += path_module(name, SRC / "e3" / "vm" / f"{name}.rs")
source += "} }\n"
source += path_module("u2", SRC / "u2" / "mod.rs")
source += path_module("u3", SRC / "u3" / "mod.rs") + path_module("u4", SRC / "u4" / "mod.rs")

with tempfile.TemporaryDirectory(prefix="euk-u4-") as temp:
    temp = Path(temp)
    root = temp / "u4_test_root.rs"
    binary = temp / "u4-tests"
    root.write_text(source, encoding="utf-8")
    subprocess.run([rustc, "--edition=2024", "--test", "-D", "warnings", str(root), "-o", str(binary)], check=True)
    r = subprocess.run([str(binary), "--test-threads=1"], capture_output=True, text=True)
    sys.stdout.write("\n".join(l for l in r.stdout.splitlines() if not l.endswith(" ok")) + "\n"); sys.stderr.write(r.stderr[-2000:])
    if r.returncode != 0:
        raise SystemExit("U4 host tests FAILED")
    n = len(re.findall(r"^test u4::tests::.* ok$", r.stdout, re.M))
    if n < MIN_TESTS:
        raise SystemExit(f"expected >= {MIN_TESTS} U4 tests, saw {n}")
    print(f"U4 host tests passed: {n} U4 tests (plus the H2/U2 tests in the same binary)")

# no_std compilation of the production (non-test) U4 tree together with its dependencies.
trap_modules = [("frame", SRC / "frame.rs"), ("gdt", SRC / "gdt.rs"), ("idt", SRC / "idt.rs"), ("stacks", SRC / "stacks.rs"), ("traps", SRC / "traps.rs")]
nostd = "#![no_std]\n#![allow(dead_code, unused_attributes)]\n" + "".join(path_module(n, p) for n, p in modules + trap_modules)
nostd += "pub use h2::nebula_memory_contract;\npub use address_space as d5_address_space;\n"
nostd += "pub mod e3 { pub mod vm {\n"
for name in ("geometry", "guard", "tlb", "x86_64"):
    nostd += path_module(name, SRC / "e3" / "vm" / f"{name}.rs")
nostd += "} }\n" + path_module("u2", SRC / "u2" / "mod.rs") + path_module("u3", SRC / "u3" / "mod.rs") + path_module("u4", SRC / "u4" / "mod.rs")
with tempfile.TemporaryDirectory(prefix="euk-u4-nostd-") as temp:
    root = Path(temp) / "u4_nostd.rs"
    root.write_text(nostd, encoding="utf-8")
    subprocess.run([rustc, "--edition=2024", "--crate-type=lib", "--crate-name=u4_nostd", "--emit=metadata",
                    "-D", "warnings", "--out-dir", temp, str(root)], check=True)
print("U4 no_std compilation passed.")
print("U4 host test suite passed.")
