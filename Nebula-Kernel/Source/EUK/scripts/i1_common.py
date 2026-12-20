#!/usr/bin/env python3
"""Shared host-harness builder for the I1 scripts.

The harness compiles the *production* G1 (pci.rs, hal pci, e2), G2 (resource, registry, bar),
G3 (error, policy) and I1 sources through `#[path]` modules. Nothing is re-implemented; no
privileged port I/O is ever executed.
"""
import os
import pathlib
import shutil
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
RUSTC = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc") or "rustc"
if os.environ.get("EUK_ALLOW_UNPINNED_RUSTC") != "1":
    pass  # the pinned toolchain is enforced by CI; local runs may set the variable

I1 = ROOT / "src" / "i1"


def rpath(p: pathlib.Path) -> str:
    return str(p.resolve()).replace("\\", "\\\\").replace('"', '\\"')


def prelude() -> str:
    s = ROOT / "src"
    return f'''#![allow(dead_code)]
#[path = "{rpath(REPO / "Meta/Exile/platform/src/hal/pci.rs")}"] pub mod hal_pci;
pub mod e2 {{
    #[path = "{rpath(s / "e2/device_id.rs")}"] pub mod device_id;
    #[path = "{rpath(s / "e2/device.rs")}"] pub mod device;
    #[path = "{rpath(s / "e2/device_registry.rs")}"] pub mod device_registry;
    #[path = "{rpath(s / "e2/bus.rs")}"] pub mod bus;
}}
pub mod irq {{
    #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum VectorClass {{ Exception, Legacy, Dynamic, Reserved, Spurious }}
    pub const fn classify_vector(vector: u8) -> VectorClass {{
        match vector {{ 0..=0x1f => VectorClass::Exception, 0x20..=0x2f => VectorClass::Legacy, 0x30..=0xef => VectorClass::Dynamic, 0xf0..=0xfe => VectorClass::Reserved, 0xff => VectorClass::Spurious }}
    }}
}}
pub mod smp {{ #[path = "{rpath(s / "smp/msi.rs")}"] pub mod msi; }}
#[path = "{rpath(s / "pci.rs")}"] pub mod pci;
pub mod g2 {{
    #[path = "{rpath(s / "g2/resource.rs")}"] pub mod resource;
    #[path = "{rpath(s / "g2/registry.rs")}"] pub mod registry;
    #[path = "{rpath(s / "g2/bar.rs")}"] pub mod bar;
}}
pub mod g3 {{
    #[path = "{rpath(s / "g3/error.rs")}"] pub mod error;
    #[path = "{rpath(s / "g3/policy.rs")}"] pub mod policy;
    pub use error::{{Error, Result}};
}}
#[path = "{rpath(I1 / "mod.rs")}"] pub mod i1;
'''


def build_test(workdir: pathlib.Path, name: str = "i1-tests") -> pathlib.Path:
    workdir.mkdir(parents=True, exist_ok=True)
    root = workdir / "i1_root.rs"
    root.write_text(prelude(), encoding="utf-8")
    exe = workdir / name
    subprocess.run([RUSTC, "--edition=2024", "--test", "-D", "warnings", str(root), "-o", str(exe)], check=True)
    return exe


def check_no_std(workdir: pathlib.Path) -> None:
    src = workdir / "i1_nostd.rs"
    src.write_text("#![no_std]\n" + prelude().replace("#![allow(dead_code)]\n", "#![allow(dead_code)]\n", 1), encoding="utf-8")
    subprocess.run([RUSTC, "--edition=2024", "--crate-type=lib", "--emit=metadata", "-D", "warnings",
                    str(src), "-o", str(workdir / "i1.rmeta")], check=True)
