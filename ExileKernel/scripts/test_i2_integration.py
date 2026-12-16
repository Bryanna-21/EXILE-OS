#!/usr/bin/env python3
"""Build-profile isolation and default-image reproducibility checks for I2."""
import hashlib, os, pathlib, subprocess, sys
ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parent
env = dict(os.environ)
env.setdefault("EUK_ALLOW_UNPINNED_RUSTC", "1")
def run(*args):
    result = subprocess.run([sys.executable, str(ROOT / "scripts" / "build.py"), *args],
                            cwd=REPO, env=env, capture_output=True, text=True, timeout=900)
    if result.returncode:
        print(result.stdout)
        print(result.stderr, file=sys.stderr)
        raise SystemExit(f"build failed: {' '.join(args) or 'default'}")
    elf = ROOT / "build" / "euk.elf"
    if not elf.is_file():
        raise SystemExit(f"build did not produce {elf}")
    return hashlib.sha256(elf.read_bytes()).hexdigest(), result.stdout + result.stderr
kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
if kernel.count("mod i2;") != 1 or "#[cfg(euk_i2)]" not in kernel or "i2::" in kernel:
    raise SystemExit("kernel I2 declaration must remain dormant and unreferenced")
if "if a.i2: a.i1 = True" not in build or "(['--cfg','euk_i2'] if a.i2 else [])" not in build:
    raise SystemExit("build.py --i2 implication/cfg wiring is incorrect")
if build.count("euk_i2") != 1:
    raise SystemExit("default build must not implicitly enable euk_i2")
default_before, _ = run()
i2_hash, _ = run("--i2")
default_after, _ = run()
if default_before != default_after:
    raise SystemExit("default image changed across the opt-in I2 build")
if default_before == i2_hash:
    print("NOTE: linker output identical for default and --i2; module may be optimized out in this profile")
print("I2 build-profile integration PASS")
print(f"default ELF sha256: {default_after}")
print(f"--i2 ELF sha256:    {i2_hash}")
print("Evidence is host/no_std build only; no QEMU or physical-hardware claim.")
