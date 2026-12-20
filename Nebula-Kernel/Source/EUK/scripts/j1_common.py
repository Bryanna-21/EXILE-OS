import os, pathlib, shutil, subprocess
ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
RUSTC = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc") or "rustc"
def rpath(p):
    return str(p.resolve()).replace("\\", "\\\\").replace('"', '\\"')
def prelude():
    import i1_common
    source = i1_common.prelude()
    anchor = "    pub use error::{Error, Result};"
    insert = f'    #[path = "{rpath(ROOT / "src/g3/interrupt.rs")}"] pub mod interrupt;\n' + anchor
    if source.count(anchor) != 1:
        raise RuntimeError("I1 harness G3 anchor changed; refusing to replace production modules")
    source = source.replace(anchor, insert, 1)
    return source + f'\n#[path = "{rpath(ROOT / "src/j1/mod.rs")}"] pub mod j1;\n'
def build_test(workdir):
    workdir.mkdir(parents=True, exist_ok=True)
    source = workdir / "j1_root.rs"
    source.write_text(prelude(), encoding="utf-8", newline="\n")
    exe = workdir / ("j1-tests.exe" if os.name == "nt" else "j1-tests")
    subprocess.run([RUSTC, "--edition=2024", "--test", "-D", "warnings", str(source), "-o", str(exe)], check=True)
    return exe
def check_no_std(workdir):
    source = workdir / "j1_nostd.rs"
    source.write_text("#![no_std]\n" + prelude(), encoding="utf-8", newline="\n")
    subprocess.run([RUSTC, "--edition=2024", "--crate-type=lib", "--emit=metadata", "-D", "warnings",
                    str(source), "-o", str(workdir / "j1.rmeta")], check=True)
