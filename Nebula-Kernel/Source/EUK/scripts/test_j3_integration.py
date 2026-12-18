
#!/usr/bin/env python3
"""Verify opt-in isolation and build the unchanged default plus explicit J3 image."""
import os, pathlib, subprocess, sys, tempfile
ROOT = pathlib.Path(__file__).resolve().parents[1]
BUILD = ROOT / "scripts" / "build.py"
KERNEL = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
SCRIPT = BUILD.read_text(encoding="utf-8")

def run(*args):
    return subprocess.run([sys.executable, str(BUILD), *args], cwd=ROOT,
                          capture_output=True, text=True, env=os.environ.copy(), timeout=900)

if '#[cfg(euk_j3)]' not in KERNEL or 'mod j3;' not in KERNEL:
    raise SystemExit("J3 module is not behind its opt-in cfg")
if "j3::" in KERNEL:
    raise SystemExit("J3 must not be invoked by the default boot path")
if "if a.j3: a.j2 = True" not in SCRIPT or "euk_j3" not in SCRIPT:
    raise SystemExit("--j3 dependency or cfg wiring missing")
J3_SOURCE = ROOT / "src" / "j3"
PRODUCTION = "\\n".join(
    path.read_text(encoding="utf-8")
    for path in J3_SOURCE.glob("*.rs")
    if path.name != "tests.rs"
)
if "begin_irq_delivery" not in PRODUCTION or "record_irq_outcome" not in PRODUCTION or "crate::irq::Outcome" not in PRODUCTION:
    raise SystemExit("J3 must mark dispatch start and record an outcome from the authoritative IRQ path")
if "irq::dispatch" in PRODUCTION or "SoftwareAckController" in PRODUCTION:
    raise SystemExit("J3 must not invoke IRQ handlers from ordinary software context")
with tempfile.TemporaryDirectory(prefix="euk-j3-build-") as temp:
    base = pathlib.Path(temp)
    default = run("--output", str(base / "default"))
    if default.returncode:
        print(default.stdout, end=""); print(default.stderr, end="")
        raise SystemExit("Default kernel build FAILED")
    if "euk_j3" in default.stdout or "euk_j2" in default.stdout:
        raise SystemExit("Default build unexpectedly enabled J3/J2")
    opt_in = run("--output", str(base / "j3"), "--j3")
    if opt_in.returncode:
        print(opt_in.stdout, end=""); print(opt_in.stderr, end="")
        raise SystemExit("Opt-in --j3 kernel build FAILED")
    for cfg in ("--cfg euk_j3", "--cfg euk_j2", "--cfg euk_j1", "--cfg euk_i1", "--cfg euk_g3"):
        if cfg not in opt_in.stdout:
            raise SystemExit(f"--j3 did not imply required predecessor cfg: {cfg}")
print("Default boot-path isolation PASS; --j3 dependency and kernel build PASS.")
