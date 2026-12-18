import os, pathlib, subprocess, sys, tempfile
ROOT = pathlib.Path(__file__).resolve().parents[1]
BUILD = ROOT / "scripts" / "build.py"
KERNEL = (ROOT / "src" / "kernel.rs").read_text()
def run(*args):
    return subprocess.run([sys.executable, str(BUILD), *args], cwd=ROOT, capture_output=True, text=True, env=os.environ.copy(), timeout=600)
if "#[cfg(euk_j2)]" not in KERNEL or "mod j2;" not in KERNEL:
    raise SystemExit("J2 module is not behind its opt-in cfg")
if "j2::" in KERNEL:
    raise SystemExit("J2 must not be invoked by the default boot path")
with tempfile.TemporaryDirectory(prefix="euk-j2-build-") as temp:
    base = pathlib.Path(temp)
    default = run("--output", str(base / "default"))
    if default.returncode:
        print(default.stdout, end=""); print(default.stderr, end="")
        raise SystemExit("Default kernel build FAILED")
    if "euk_j2" in default.stdout or "euk_j1" in default.stdout or "euk_i1" in default.stdout:
        raise SystemExit("Default build unexpectedly enabled J2/J1/I1")
    opt_in = run("--output", str(base / "j2"), "--j2")
    if opt_in.returncode:
        print(opt_in.stdout, end=""); print(opt_in.stderr, end="")
        raise SystemExit("Opt-in --j2 kernel build FAILED")
    for cfg in ("--cfg euk_j2", "--cfg euk_j1", "--cfg euk_i1", "--cfg euk_g3"):
        if cfg not in opt_in.stdout: raise SystemExit(f"--j2 did not imply required cfg: {cfg}")
print("Default build isolation PASS; --j2 dependency and kernel build PASS.")
