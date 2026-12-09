#!/usr/bin/env python3
"""F3 build-configuration and no-CR3 guards (host-runnable; NOT a QEMU test).

Checks that the F3 self-test is strictly opt-in, that the flag/cfg wiring is intact,
that G1 (`euk_pci`) still composes with it, and that the inactive-root model and the
kernel hook contain no instruction that could switch or flush the live address space.
Builds use EUK_TARGET=host (link check only) unless the real target is installed, and
inherit EUK_ALLOW_UNPINNED_RUSTC from the environment; they never bypass the version check.
"""
import os, re, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "scripts" / "build.py"
env = dict(os.environ)
env.setdefault("EUK_TARGET", "host")


def build(*flags, expect_ok=True):
    with tempfile.TemporaryDirectory() as out:
        r = subprocess.run([sys.executable, str(BUILD), "--output", out, *flags],
                           env=env, capture_output=True, text=True)
        if expect_ok:
            assert r.returncode == 0, (flags, "stdout:\\n" + r.stdout[-8000:], "stderr:\\n" + r.stderr[-12000:])
            return (Path(out) / "kernel.a").read_bytes()
        assert r.returncode != 0, (flags, "expected failure")
        return r.stdout + r.stderr


# 1. fault flag cannot be used alone
msg = build("--vm-selftest-fault", expect_ok=False)
assert "--vm-selftest-fault requires --vm-selftest" in msg, msg
print("PASS --vm-selftest-fault requires --vm-selftest")

# 2. cfg mapping is wired in build.py
src = (ROOT / "scripts" / "build.py").read_text()
assert "['--cfg','euk_vm_selftest'] if a.vm_selftest" in src
assert "['--cfg','fault_vm_selftest'] if a.vm_selftest_fault" in src
assert re.search(r"\['--cfg',\s*'euk_pci'\]\s*if\s*\(a\.pci\s+or\s+a\.g2\s+or\s+a\.g3\)", src), "G1/G2/G3 euk_pci cfg must remain"
print("PASS cfg mapping (euk_vm_selftest, fault_vm_selftest, euk_pci)")

# 3. default build carries no F3 runtime; opt-in build does; G1 composes
marker = b"EUK VM: selftest start"
assert marker not in build(), "default build must not contain the F3 self-test"
assert marker in build("--vm-selftest"), "opt-in build must contain it"
assert marker in build("--pci", "--vm-selftest"), "G1 + F3 must compose"
assert marker not in build("--pci"), "G1 alone must not pull in F3"
print("PASS default/opt-in/G1-composition builds")

# 4. static: nothing in the inactive-root path can write CR3 or execute invlpg
forbidden = re.compile(r"mov\s+cr3\s*,|cr3\s*,\s*\{|\binvlpg\b|\bwrite_cr3\b|\bLocalTlb\b")
files = [ROOT / "src/vm_selftest.rs", *sorted((ROOT / "src/e3/vm/mission_f").glob("*.rs")),
         ROOT / "src/e3/vm/protect.rs"]
for f in files:
    for n, line in enumerate(f.read_text().splitlines(), 1):
        code = line.split("//")[0]
        assert not forbidden.search(code), f"{f.relative_to(ROOT)}:{n}: {line.strip()}"
hook = (ROOT / "src/vm_selftest.rs").read_text()
assert re.findall(r"mov\s+\{\}\s*,\s*cr3", hook) == ["mov {}, cr3"], "hook may only READ cr3"
kernel = (ROOT / "src/kernel.rs").read_text()
assert re.search(r"#\[cfg\(euk_vm_selftest\)\]\s*\n\s*mod vm_selftest;", kernel)
assert re.search(r"#\[cfg\(euk_vm_selftest\)\]\s*\n\s*vm_selftest::run", kernel)
print("PASS no CR3 write / invlpg in inactive-root model and hook; hook is cfg-gated")
print("F3 config checks passed")
