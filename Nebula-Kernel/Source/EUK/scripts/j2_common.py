import os, pathlib, shutil, subprocess
import j1_common
ROOT = pathlib.Path(__file__).resolve().parents[1]
RUSTC = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc") or "rustc"

def rpath(p):
    return str(p.resolve()).replace("\\", "\\\\").replace('"', '\\"')

def prelude():
    contract = ROOT.parents[2] / "Nebula-Kernel" / "Core" / "Interrupts" / "src" / "lib.rs"
    shared = (
        f'#[allow(unused_attributes)]\n#[path = "{rpath(contract)}"]\n'
        "pub mod nebula_interrupt_contract;\n"
    )
    base = j1_common.prelude()
    # J1 includes a lightweight IRQ classifier; J2 must replace it with the
    # production IRQ table below. Match the rendered prelude (single braces),
    # not the doubled braces used by the source f-string in j1_common.py.
    irq_stub = (
        "pub mod irq {\\n"
        "    #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum VectorClass { Exception, Legacy, Dynamic, Reserved, Spurious }\\n"
        "    pub const fn classify_vector(vector: u8) -> VectorClass {\\n"
        "        match vector { 0..=0x1f => VectorClass::Exception, 0x20..=0x2f => VectorClass::Legacy, 0x30..=0xef => VectorClass::Dynamic, 0xf0..=0xfe => VectorClass::Reserved, 0xff => VectorClass::Spurious }\\n"
        "    }\\n"
        "}\\n"
    )
    if base.count(irq_stub) != 1:
        raise RuntimeError("J1 harness IRQ stub changed; refusing to build a duplicate IRQ module")
    base = base.replace(irq_stub, "", 1)
    lines = base.splitlines(keepends=True)
    boundary = 0
    while boundary < len(lines) and lines[boundary].lstrip().startswith("#!["):
        boundary += 1
    return (
        "".join(lines[:boundary])
        + shared
        + "".join(lines[boundary:])
        + f'\n#[path = "{rpath(ROOT / "src/frame.rs")}"] pub mod frame;\n'
        + f'#[path = "{rpath(ROOT / "src/irq.rs")}"] pub mod irq;\n'
    )

def build_test(workdir):
    workdir.mkdir(parents=True, exist_ok=True)
    src = workdir / "j2_root.rs"
    src.write_text(prelude(), encoding="utf-8", newline="\n")
    exe = workdir / ("j2-tests.exe" if os.name == "nt" else "j2-tests")
    subprocess.run([RUSTC, "--edition=2024", "--test", "-D", "warnings", str(src), "-o", str(exe)], check=True)
    return exe

def check_no_std(workdir):
    src = workdir / "j2_nostd.rs"
    src.write_text("#![no_std]\n" + prelude(), encoding="utf-8", newline="\n")
    subprocess.run([RUSTC, "--edition=2024", "--target", "x86_64-unknown-none", "--crate-type=lib", "--emit=metadata", "-D", "warnings", str(src), "-o", str(workdir / "j2.rmeta")], check=True)
