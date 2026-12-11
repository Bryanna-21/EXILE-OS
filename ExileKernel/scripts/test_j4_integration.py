#!/usr/bin/env python3
"""Check J4 cfg isolation and execute default plus --j4 builds."""
import os, pathlib, re, subprocess, sys, tempfile
ROOT=pathlib.Path(__file__).resolve().parents[1]
KERNEL=(ROOT/"src/kernel.rs").read_text(encoding="utf-8")
BUILD=ROOT/"scripts/build.py"
SCRIPT=BUILD.read_text(encoding="utf-8")
if '#[cfg(euk_j4)]' not in KERNEL or 'mod j4;' not in KERNEL: raise SystemExit("J4 module cfg missing")
if "j4::" in KERNEL: raise SystemExit("J4 must not be invoked from boot path")
if "--j4" not in SCRIPT or "if a.j4: a.j3 = True" not in SCRIPT or "euk_j4" not in SCRIPT: raise SystemExit("J4 build dependency/cfg missing")
if "if a.j3: a.j2 = True" not in SCRIPT: raise SystemExit("J3 predecessor dependency missing")
if "if a.j2: a.j1 = True" not in SCRIPT: raise SystemExit("J2 predecessor dependency missing")
SRC=ROOT/"src/j4"
production="\n".join(p.read_text(encoding="utf-8") for p in SRC.glob("*.rs") if p.name!="tests.rs")
for token in ("pub fn prepare_route","pub fn commit","pub fn abort","pub fn retire_route","pub fn audit"):
    if token not in production: raise SystemExit("Missing architecture contract: "+token)
if not re.search(r"HARDWARE_OPERATIONS_SUPPORTED\\s*:\\s*bool\\s*=\\s*false", production):
    raise SystemExit("Missing architecture contract: hardware operations remain unsupported")
if "irq::dispatch" in production or "asm!" in production or "read_volatile" in production: raise SystemExit("Forbidden hardware execution path in J4")
with tempfile.TemporaryDirectory(prefix="euk-j4-build-") as tmp:
    def run(*args):
        return subprocess.run([sys.executable,str(BUILD),"--output",str(pathlib.Path(tmp)/args[0]),*args[1:]],cwd=ROOT,capture_output=True,text=True,env=os.environ.copy(),timeout=900)
    default=run("default")
    if default.returncode: print(default.stdout);print(default.stderr);raise SystemExit("Default kernel build failed")
    if "euk_j4" in default.stdout: raise SystemExit("Default build unexpectedly enabled J4")
    opt=run("j4","--j4")
    if opt.returncode: print(opt.stdout);print(opt.stderr);raise SystemExit("--j4 kernel build failed")
    for cfg in ("euk_j4","euk_j3","euk_j2","euk_j1","euk_i1","euk_g3"):
        if "--cfg "+cfg not in opt.stdout: raise SystemExit("--j4 missing predecessor cfg "+cfg)
print("J4 default isolation and explicit dependency-chain builds PASS.")
