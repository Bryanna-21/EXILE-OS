#!/usr/bin/env python3
"""I1 integration tests: real G1/G2/G3 composition, build-flag isolation, default-image identity.

    python3 ExileKernel/scripts/test_i1_integration.py [--regressions]

Every step is reported separately. A step that cannot run here prints SKIPPED with the reason;
it is never reported as passed.
"""
import hashlib
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import i1_common as c  # noqa: E402

ROOT, REPO = c.ROOT, c.REPO
BASE = "a57853f8dc53e0aaae5d86441e81685e29a9d7cd"
results = []


def report(name, status, detail=""):
    results.append((name, status))
    print(f"[{status}] {name}" + (f": {detail}" if detail else ""), flush=True)


def sh(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, **kw)


# 1. The harness composes production sources only.
pre = c.prelude()
paths = re.findall(r'#\[path = "([^"]+)"\]', pre)
ok = all(pathlib.Path(p.replace("\\\\", "\\")).is_file() for p in paths)
stubbed = re.search(r"mod\s+(pci|e2|g2|g3)\s*\{\s*(#\[derive|pub\s+(enum|struct))", pre)
required = ("src/pci.rs", "g2/bar.rs", "g2/registry.rs", "g3/policy.rs", "i1/mod.rs", "e2/device_id.rs", "hal/pci.rs")
have = all(any(p.replace("\\\\", "/").endswith(r) for p in paths) for r in required)
report("harness uses production G1/G2/G3/I1 sources", "PASS" if ok and have and not stubbed else "FAIL",
       f"{len(paths)} #[path] modules")

# 2. G-series composition tests (real pci::decode_bar, G2 decoder/manager, G3 policy).
with tempfile.TemporaryDirectory(prefix="euk-i1-int-") as t:
    work = pathlib.Path(t)
    try:
        exe = c.build_test(work, "i1-int")
        env = dict(os.environ, RUST_MIN_STACK="67108864")
        for label, flt in (("G1 BAR cross-check", "i1::tests::g1_"), ("G1+G2 adapter transactions", "i1::tests::adapter_"),
                           ("G3 policy preservation", "i1::tests::g3_policy"), ("dormancy", "i1::tests::default_boot_path")):
            r = sh([str(exe), flt, "--test-threads=1"], env=env)
            m = re.search(r"(\d+) passed; (\d+) failed", r.stdout)
            good = r.returncode == 0 and m and int(m.group(1)) > 0 and m.group(2) == "0"
            report(label, "PASS" if good else "FAIL", f"{m.group(1)} tests" if m else r.stderr[-200:])
    except subprocess.CalledProcessError as e:
        report("harness build", "FAIL", str(e))

# 3. Build-flag isolation and image identity (host target: no bare-metal sysroot here).
env = dict(os.environ, EUK_ALLOW_UNPINNED_RUSTC="1", EUK_TARGET=os.environ.get("EUK_TARGET", "host"))


def build(root, *flags):
    r = sh([sys.executable, str(root / "scripts" / "build.py"), *flags], env=env, timeout=600)
    elf = root / "build" / "euk.elf"
    return r, (hashlib.sha256(elf.read_bytes()).hexdigest() if r.returncode == 0 and elf.is_file() else None)


rd, h_default = build(ROOT)
report("default kernel build", "PASS" if h_default else "FAIL", "no --i1; check.py: " + ("ok" if "checks PASS" in rd.stdout else "?"))
leak = "euk_i1" in (rd.stdout + rd.stderr)
report("default build does not enable euk_i1", "FAIL" if leak else "PASS")
ri, h_i1 = build(ROOT, "--i1")
report("explicit --i1 build", "PASS" if h_i1 else "FAIL", "euk_i1 cfg present" if "--cfg euk_i1" in ri.stdout else "cfg missing")
warn = [l for l in (ri.stdout + ri.stderr).splitlines() if re.search(r"-->\s+EUK/src/i1/", l)]
report("--i1 build emits no warnings from I1 code", "FAIL" if warn else "PASS", f"{len(warn)} warning sites")

# 4. Default image identity against the verified base (needs git + base commit).
if shutil.which("git") and sh(["git", "-C", str(REPO), "cat-file", "-e", BASE + "^{commit}"]).returncode == 0:
    with tempfile.TemporaryDirectory(prefix="euk-i1-base-") as t:
        tmp = pathlib.Path(t)
        tar = tmp / "base.tar"
        subprocess.run(["git", "-C", str(REPO), "archive", "-o", str(tar), BASE, "ExileKernel", "Meta/Exile/platform/src/hal"], check=True)
        with tarfile.open(tar) as tf:
            tf.extractall(tmp / "base", filter="data")
        # Align the baseline's source-line metadata with all kernel.rs insertions since I1:
        # Phase 1 adds four lines after H3; K5/K4 add eight after H5; J1-J4 add twenty
        # after G3; and the dormant K3 runtime hook adds three after U3. The F5 module
        # declarations are appended at EOF and therefore shift no earlier source locations.
        # Rust embeds source line numbers in .rodata, so blank-line padding preserves the
        # original compiled code while making panic metadata comparable. No opt-in cfg is enabled.
        def sections(root, flags=()):
            r, _ = build(root, *flags)
            elf = root / "build" / "euk.elf"
            out = {}
            for sec in (".text", ".rodata", ".data"):
                dst = tmp / "sec.bin"
                if shutil.which("objcopy") and sh(["objcopy", "-O", "binary", "-j", sec, str(elf), str(dst)]).returncode == 0:
                    out[sec] = hashlib.sha256(dst.read_bytes()).hexdigest()
            return out

        base_root = tmp / "base" / "ExileKernel"
        sec_base = sections(base_root)
        k = base_root / "src" / "kernel.rs"
        text = k.read_text(encoding="utf-8")
        # Phase 1 adds a four-line cfg-gated runtime declaration immediately after H3.
        h3_anchor = "#[allow(dead_code)]\nmod h3;\n"
        assert text.count(h3_anchor) == 1
        text = text.replace(h3_anchor, h3_anchor + "\n" * 4)
        h5_anchor = "#[cfg(euk_h5)]\n#[allow(dead_code)]\nmod h5;\n"
        assert text.count(h5_anchor) == 1
        text = text.replace(h5_anchor, h5_anchor + "\n" * 8)
        anchor = "#[cfg(euk_g3)]\n#[allow(dead_code)]\nmod g3;\n"
        assert text.count(anchor) == 1
        text = text.replace(anchor, anchor + "\n" * 16)
        u3_anchor = "super::u3_run(&mut adapter, outcome.root);\n"
        assert text.count(u3_anchor) == 1
        address_anchor = "mod address_space;\n"
        assert text.count(address_anchor) == 1
        # Mainline inserted fourteen kernel.rs lines before this declaration.
        # Match those source-line offsets without changing compiled instructions.
        text = text.replace(address_anchor, address_anchor + "\n" * 14)
        k.write_text(text.replace(u3_anchor, u3_anchor + "\n" * 3), encoding="utf-8", newline="\n")
        sec_shift = sections(base_root)
        # The last ROOT build was --i1, so rebuild the default image for a fresh comparison.
        build(ROOT)
        sec_now = {}
        for sec in (".text", ".rodata", ".data"):
            dst = tmp / "sec.bin"
            if shutil.which("objcopy") and sh(["objcopy", "-O", "binary", "-j", sec, str(ROOT / "build" / "euk.elf"), str(dst)]).returncode == 0:
                sec_now[sec] = hashlib.sha256(dst.read_bytes()).hexdigest()
        if len(sec_base) == 3 and len(sec_now) == 3:
            report("default .text and .data identical to the base commit's",
                   "PASS" if sec_now[".text"] == sec_base[".text"] and sec_now[".data"] == sec_base[".data"] else "FAIL",
                   ".text " + sec_now[".text"][:12])
            report("default .rodata identical to base with the same line shift",
                   "PASS" if sec_now[".rodata"] == sec_shift[".rodata"] else "FAIL")
        else:
            report("default image sections compared with base", "SKIPPED", "objcopy unavailable or base build failed")
else:
    report("default image sections compared with base", "SKIPPED", "git or base commit unavailable")
# Leave the working tree's default build in place.
build(ROOT)

# 5. Optional G/H/F regression scripts, each reported on its own.
if "--regressions" in sys.argv:
    env["RUST_MIN_STACK"] = "67108864"
    for script in ("test_pci.py", "test_g2.py", "test_g3.py", "test_g4.py", "test_g5.py", "test_h2.py", "test_h3.py",
                   "audit_h1.py", "audit_h2.py", "audit_h3.py", "audit_g3.py"):
        p = ROOT / "scripts" / script
        if not p.is_file():
            report(script, "SKIPPED", "not present")
            continue
        r = sh([sys.executable, str(p)], env=env, timeout=900)
        report(script, "PASS" if r.returncode == 0 else "FAIL", (r.stdout + r.stderr).strip().splitlines()[-1][:120] if (r.stdout + r.stderr).strip() else "")

failed = [n for n, s in results if s == "FAIL"]
print(f"\nI1 integration: {sum(s == 'PASS' for _, s in results)} passed, {len(failed)} failed, {sum(s == 'SKIPPED' for _, s in results)} skipped")
raise SystemExit(1 if failed else 0)
