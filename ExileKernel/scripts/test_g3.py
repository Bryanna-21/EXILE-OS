#!/usr/bin/env python3
"""G3 host tests and no_std metadata check; hardware configuration access is mocked."""
import os
import pathlib
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
RUSTC = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")

if not RUSTC:
    raise SystemExit("G3 tests require rustc; no Rust compiler was found")


def rust_path(path: pathlib.Path) -> str:
    resolved = str(path.resolve())
    cygpath = shutil.which("cygpath")
    if cygpath:
        resolved = subprocess.run(
            [cygpath, "-m", resolved],
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip()
    return resolved.replace("\\", "\\\\").replace('"', '\\"')


G3 = ROOT / "src" / "g3"
G2 = ROOT / "src" / "g2"
E2 = ROOT / "src" / "e2"

PRELUDE = f'''#![allow(dead_code)]
pub mod e2 {{
    #[path="{rust_path(E2 / "device_id.rs")}"]
    pub mod device_id;
}}
pub mod pci {{
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum BarKind {{ IoPort, Memory32, MemoryBelow1M, Memory64 }}
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct BarInfo {{
        pub base: u64,
        pub kind: BarKind,
        pub prefetchable: bool,
    }}
    pub struct PciFunction {{ pub bars: [Option<BarInfo>; 6] }}
    pub trait ConfigPortAccess {{}}
    pub struct ConfigMechanism1<P>(pub P);
    impl<P: ConfigPortAccess> ConfigMechanism1<P> {{
        pub fn read_dword(
            &mut self,
            _bus: u8,
            _device: u8,
            _function: u8,
            _offset: u16,
        ) -> Result<u32, ()> {{
            Ok(0)
        }}
    }}
}}
pub mod g2 {{
    #[path="{rust_path(G2 / "resource.rs")}"]
    pub mod resource;
    #[path="{rust_path(G2 / "registry.rs")}"]
    pub mod registry;
    #[path="{rust_path(G2 / "bar.rs")}"]
    pub mod bar;
}}
#[path="{rust_path(G3 / "mod.rs")}"]
pub mod g3;
'''

with tempfile.TemporaryDirectory(prefix="euk-g3-") as temporary_directory:
    temp = pathlib.Path(temporary_directory)
    root_source = temp / "g3_root.rs"
    root_source.write_text(PRELUDE, encoding="utf-8")

    executable = temp / ("g3-tests.exe" if os.name == "nt" else "g3-tests")
    subprocess.run(
        [
            RUSTC,
            "--edition=2024",
            "--test",
            "-D",
            "warnings",
            str(root_source),
            "-o",
            str(executable),
        ],
        check=True,
    )

    result = subprocess.run(
        [str(executable), "--test-threads=1"],
        check=True,
        capture_output=True,
        text=True,
    )
    print(result.stdout, end="")

    no_std_source = temp / "g3_nostd.rs"
    no_std_source.write_text("#![no_std]\n" + PRELUDE, encoding="utf-8")
    subprocess.run(
        [
            RUSTC,
            "--edition=2024",
            "--crate-type=lib",
            "--emit=metadata",
            "-D",
            "warnings",
            str(no_std_source),
            "-o",
            str(temp / "g3.rmeta"),
        ],
        check=True,
    )

print("G3 host tests and no_std metadata check passed.")
