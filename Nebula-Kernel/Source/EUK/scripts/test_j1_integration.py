import os, pathlib, subprocess, sys, tempfile
ROOT = pathlib.Path(__file__).resolve().parents[1]
BUILD = ROOT / "scripts" / "build.py"
def run(*args):
    return subprocess.run([sys.executable, str(BUILD), *args], cwd=ROOT,
                          capture_output=True, text=True, env=os.environ.copy(), timeout=600)
with tempfile.TemporaryDirectory(prefix="euk-j1-build-") as temp:
    base = pathlib.Path(temp)
    default = run("--output", str(base / "default"))
    if default.returncode:
        print(default.stdout, end=""); print(default.stderr, end="")
        raise SystemExit("Default kernel build FAILED")
    if "euk_j1" in default.stdout or "euk_i1" in default.stdout:
        raise SystemExit("Default build unexpectedly enabled J1/I1")
    opt_in = run("--output", str(base / "j1"), "--j1")
    if opt_in.returncode:
        print(opt_in.stdout, end=""); print(opt_in.stderr, end="")
        raise SystemExit("Opt-in --j1 build FAILED")
    if "--cfg euk_j1" not in opt_in.stdout or "--cfg euk_i1" not in opt_in.stdout:
        raise SystemExit("--j1 did not emit both euk_j1 and euk_i1 cfgs")
print("Default build isolation PASS; explicit --j1 build PASS.")
