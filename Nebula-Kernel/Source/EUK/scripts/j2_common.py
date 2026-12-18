import os, pathlib, shutil, subprocess
import j1_common
ROOT = pathlib.Path(__file__).resolve().parents[1]
RUSTC = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc") or "rustc"

def rpath(p):
    return str(p.resolve()).replace("\\", "\\\\").replace('"', '\\"')

def prelude():
    source = j1_common.prelude()
    dummy = '''pub mod irq {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum VectorClass { Exception, Legacy, Dynamic, Reserved, Spurious }
    pub const fn classify_vector(vector: u8) -> VectorClass {
        match vector { 0..=0x1f => VectorClass::Exception, 0x20..=0x2f => VectorClass::Legacy, 0x30..=0xef => VectorClass::Dynamic, 0xf0..=0xfe => VectorClass::Reserved, 0xff => VectorClass::Spurious }
    }
}'''
    actual = f'''#[path = "{rpath(ROOT / "src/frame.rs")}"] pub mod frame;
#[path = "{rpath(ROOT / "src/irq.rs")}"] pub mod irq;'''
    if source.count(dummy) != 1:
        raise RuntimeError("J1 host prelude IRQ stub changed; refusing to substitute the production IRQ module")
    source = source.replace(dummy, actual, 1)
    source += f'\n#[path = "{rpath(ROOT / "src/j2/mod.rs")}"] pub mod j2;\n'
    return source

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
