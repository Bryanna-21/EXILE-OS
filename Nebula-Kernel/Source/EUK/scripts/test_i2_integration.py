#!/usr/bin/env python3
"""I2 opt-in isolation and base-image regression checks."""
import hashlib, os, pathlib, shutil, subprocess, sys, tempfile
ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
env = dict(os.environ)
env.setdefault("EUK_ALLOW_UNPINNED_RUSTC", "1")

def build(tree, *flags):
    kernel = tree / "Nebula-Kernel" / "Source" / "EUK"
    result = subprocess.run([sys.executable, str(kernel / "scripts" / "build.py"), *flags],
                            cwd=tree, env=env, capture_output=True, text=True, timeout=900)
    if result.returncode:
        print(result.stdout)
        print(result.stderr, file=sys.stderr)
        raise SystemExit(f"build failed: {' '.join(flags) or 'default'}")
    elf = kernel / "build" / "euk.elf"
    if not elf.is_file():
        raise SystemExit(f"build did not produce {elf}")
    return elf

def section_hashes(elf, work, label):
    objcopy = shutil.which("objcopy")
    if not objcopy:
        return None
    result = {}
    for section in (".text", ".data"):
        target = work / f"{label}-{section[1:]}.bin"
        subprocess.run([objcopy, "-O", "binary", "-j", section, str(elf), str(target)], check=True)
        result[section] = hashlib.sha256(target.read_bytes()).hexdigest()
    return result

kernel_src = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
build_src = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
if kernel_src.count("mod i2;") != 1 or "#[cfg(euk_i2)]" not in kernel_src or "i2::" in kernel_src:
    raise SystemExit("kernel I2 declaration must remain dormant and unreferenced")
if "if a.i2: a.i1 = True" not in build_src or "(['--cfg','euk_i2'] if a.i2 else [])" not in build_src:
    raise SystemExit("build.py --i2 implication/cfg wiring is incorrect")
if build_src.count("euk_i2") != 1:
    raise SystemExit("default build must not implicitly enable euk_i2")
base = subprocess.run(["git", "-C", str(REPO), "merge-base", "origin/main", "HEAD"],
                      capture_output=True, text=True)
base_sha = base.stdout.strip() if base.returncode == 0 else ""
if not base_sha:
    raise SystemExit("cannot identify the verified main base commit")
with tempfile.TemporaryDirectory(prefix="euk-i2-integration-") as temp:
    work = pathlib.Path(temp)
    before = section_hashes(build(REPO), work, "default-before")
    build(REPO, "--i2")
    after = section_hashes(build(REPO), work, "default-after")
    if before and after and before != after:
        raise SystemExit("default .text/.data changed after the opt-in --i2 build")
    base_tree = work / "base"
    subprocess.run(["git", "-C", str(REPO), "worktree", "add", "--detach", str(base_tree), base_sha], check=True)
    try:
        baseline = section_hashes(build(base_tree), work, "base")
        if before and baseline:
            for section in (".text", ".data"):
                if before[section] != baseline[section]:
                    raise SystemExit(f"default {section} differs from main base {base_sha[:12]}")
    finally:
        subprocess.run(["git", "-C", str(REPO), "worktree", "remove", "--force", str(base_tree)],
                       check=False, capture_output=True)
    changed_kernel = subprocess.run(["git", "-C", str(REPO), "diff", "--name-only", base_sha, "--", "Kernel"],
                                    capture_output=True, text=True, check=True).stdout.strip()
    if changed_kernel:
        raise SystemExit("legacy Kernel/ tree changed: " + changed_kernel)
    if before and baseline:
        print("default .text and .data match verified main base and remain unchanged by --i2")
    else:
        print("section-level base comparison SKIPPED (objcopy unavailable)")
print("I2 build-profile integration PASS")
print("Evidence scope: host/no_std builds only; no QEMU or physical-hardware claim.")
