
import os, pathlib, shutil, subprocess
import j2_common

ROOT = pathlib.Path(__file__).resolve().parents[1]
RUSTC = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc") or "rustc"

def path_literal(path):
    return str(path.resolve()).replace("\\", "\\\\").replace('"', '\\"')

def prelude():
    contract = ROOT.parents[2] / "Nebula-Kernel" / "Core" / "Interrupts" / "src" / "lib.rs"
    shared = (
        f'#[allow(unused_attributes)]\n#[path = "{path_literal(contract)}"]\n'
        "pub mod nebula_interrupt_contract;\n"
    )
    base = j2_common.prelude()
    lines = base.splitlines(keepends=True)
    boundary = 0
    while boundary < len(lines) and lines[boundary].lstrip().startswith("#!["):
        boundary += 1
    return (
        "".join(lines[:boundary])
        + shared
        + "".join(lines[boundary:])
        + f'\n#[path = "{path_literal(ROOT / "src/j3/mod.rs")}"] pub mod j3;\n'
    )

def build_test(workdir):
    workdir.mkdir(parents=True, exist_ok=True)
    source = workdir / "j3_root.rs"
    source.write_text(prelude(), encoding="utf-8", newline="\n")
    binary = workdir / ("j3-tests.exe" if os.name == "nt" else "j3-tests")
    subprocess.run([RUSTC, "--edition=2024", "--test", "-D", "warnings", str(source), "-o", str(binary)], check=True)
    return binary

def check_no_std(workdir):
    source = workdir / "j3_nostd.rs"
    source.write_text("#![no_std]\n" + prelude(), encoding="utf-8", newline="\n")
    subprocess.run([RUSTC, "--edition=2024", "--target", "x86_64-unknown-none",
                    "--crate-type=lib", "--emit=metadata", "-D", "warnings",
                    str(source), "-o", str(workdir / "j3.rmeta")], check=True)
