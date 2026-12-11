#!/usr/bin/env python3
"""Offline tests for the I1 integration patcher using synthetic source fixtures."""
import pathlib
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
APPLY = ROOT / "scripts" / "apply_i1.py"
KERNEL_BASE = """#[cfg(euk_g3)]
#[allow(dead_code)]
mod g3;

use core::panic::PanicInfo;
"""
BUILD_BASE = """import argparse
p = argparse.ArgumentParser()
p.add_argument('--g3', action='store_true')
p.add_argument('--g4', action='store_true')
a = p.parse_args()
cfg = (['--cfg','euk_g3'] if a.g3 else []) + (['--cfg','euk_g4'] if a.g4 else [])
"""

def run(root, *extra):
    return subprocess.run([sys.executable, str(APPLY), "--root", str(root),
                           "--skip-base-check", *extra], capture_output=True, text=True)

def make_tree(tmp):
    (tmp / "src" / "i1").mkdir(parents=True)
    (tmp / "scripts").mkdir()
    (tmp / "src" / "i1" / "mod.rs").write_text("// I1")
    for name in ("audit_i1.py", "test_i1.py"):
        (tmp / "scripts" / name).write_text("# fixture")
    (tmp / "src" / "kernel.rs").write_text(KERNEL_BASE)
    (tmp / "scripts" / "build.py").write_text(BUILD_BASE)

with tempfile.TemporaryDirectory(prefix="euk-apply-i1-") as t:
    root = pathlib.Path(t); make_tree(root)
    r = run(root, "--check")
    assert r.returncode != 0 and "NOT applied" in r.stdout + r.stderr, r
    r = run(root); assert r.returncode == 0, r.stderr
    k = (root / "src" / "kernel.rs").read_text()
    b = (root / "scripts" / "build.py").read_text()
    assert k.count("mod i1;") == 1 and "i1::" not in k
    assert "if a.i1: a.g3 = True" in b
    assert b.count("euk_i1") == 1
    r = run(root); assert r.returncode == 0 and r.stdout.count("already applied") == 2, r.stdout
    assert run(root, "--check").returncode == 0
    print("apply: synthetic integration, idempotence and --check passed")

with tempfile.TemporaryDirectory(prefix="euk-apply-i1-") as t:
    root = pathlib.Path(t); make_tree(root)
    k = root / "src" / "kernel.rs"
    k.write_text(k.read_text().replace("mod g3;", "mod g3_renamed;"))
    before = (k.read_bytes(), (root / "scripts" / "build.py").read_bytes())
    r = run(root)
    assert r.returncode != 0 and "anchor" in r.stdout + r.stderr
    assert before == (k.read_bytes(), (root / "scripts" / "build.py").read_bytes())
    print("apply: missing anchor aborts without partial writes")

with tempfile.TemporaryDirectory(prefix="euk-apply-i1-") as t:
    root = pathlib.Path(t); make_tree(root)
    shutil.rmtree(root / "src" / "i1")
    r = run(root)
    assert r.returncode != 0 and "overlay files are missing" in r.stdout + r.stderr
    print("apply: missing overlay files rejected")
print("test_apply_i1 passed")
