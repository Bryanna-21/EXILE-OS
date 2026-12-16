#!/usr/bin/env python3
"""I1 integration tests: real G1/G2/G3 composition, build-flag isolation, default-image identity.

    python3 ExileKernel/scripts/test_i1_integration.py [--regressions]

Every step is reported separately. A step that cannot run here prints SKIPPED with the reason;
it is never reported as passed.
"""
import hashlib
import json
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
# Compare against the immutable PR base from the event payload. A merge-base can
# be substantially older when a downstream candidate selectively syncs newer mainline
# integration files; that would compare against the wrong kernel image.
event_path = os.environ.get("GITHUB_EVENT_PATH")
try:
    event = json.loads(pathlib.Path(event_path).read_text(encoding="utf-8")) if event_path else {}
    event_base = event.get("pull_request", {}).get("base", {}).get("sha", "")
except (OSError, json.JSONDecodeError):
    event_base = ""
BASE = event_base or ((subprocess.run(["git", "-C", str(REPO), "merge-base", "HEAD", "FETCH_HEAD"], capture_output=True, text=True).stdout.strip() if shutil.which("git") else "") or "f5e96df6eb381ad7cf3bdc9fbe02bc83122b287f")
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

# 4. Default image identity against the exact PR base (main merge-base).
# K3's high-half ACPI skip is compile-time gated. With euk_k3_runtime disabled,
# the default profile must retain the exact mainline image sections; this verifies
# the K3 fix does not leak strings or code into the ordinary boot image.
if shutil.which("git") and sh(["git", "-C", str(REPO), "cat-file", "-e", BASE + "^{commit}"]).returncode == 0:
    with tempfile.TemporaryDirectory(prefix="euk-i1-base-") as t:
        tmp = pathlib.Path(t)
        tar = tmp / "base.tar"
        subprocess.run([ "git", "-C", str(REPO), "archive", "-o", str(tar), BASE, "ExileKernel", "Meta/Exile/platform/src/hal"], check=True)
        with tarfile.open(tar) as tf:
            tf.extractall(tmp / "base", filter="data")

        def sections(root):
            r, _ = build(root)
            elf = root / "build" / "euk.elf"
            out = {}
            for sec in (".text", ".rodata", ".data"):
                dst = tmp / "sec.bin"
                if shutil.which("objcopy") and sh(["objcopy", "-O", "binary", "-j", sec, str(elf), str(dst)]).returncode == 0:
                    out[sec] = hashlib.sha256(dst.read_bytes()).hexdigest()
            return out

        base_root = tmp / "base" / "ExileKernel"
        sec_base = sections(base_root)
        build(ROOT)
        sec_now = {}
        for sec in (".text", ".rodata", ".data"):
            dst = tmp / "sec.bin"
            if shutil.which("objcopy") and sh(["objcopy", "-O", "binary", "-j", sec, str(ROOT / "build" / "euk.elf"), str(dst)]).returncode == 0:
                sec_now[sec] = hashlib.sha256(dst.read_bytes()).hexdigest()
        print(f"I1 default-image baseline commit: {BASE}", flush=True)
        if len(sec_base) == 3 and len(sec_now) == 3:
            if sec_now[".rodata"] != sec_base[".rodata"]:
                def rodata_strings(root, label):
                    elf = root / "build" / "euk.elf"
                    dst = tmp / (label + "-rodata.bin")
                    if not shutil.which("objcopy") or sh(["objcopy", "-O", "binary", "-j", ".rodata", str(elf), str(dst)]).returncode != 0:
                        return set()
                    return {value.decode("ascii", "replace") for value in re.findall(rb"[ -~]{8,}", dst.read_bytes())}

                base_strings = rodata_strings(base_root, "base")
                current_strings = rodata_strings(ROOT, "current")
                print("I1 .rodata added strings:", sorted(current_strings - base_strings)[:60], flush=True)
                print("I1 .rodata removed strings:", sorted(base_strings - current_strings)[:60], flush=True)
                print("I1 .rodata hashes:", sec_base[".rodata"], sec_now[".rodata"], flush=True)
                # Keep the byte-identity gate strict, but expose enough evidence to locate
                # non-string/layout changes instead of guessing from printable strings.
                def section_bytes(root, label):
                    elf = root / "build" / "euk.elf"
                    dst = tmp / (label + "-rodata-compare.bin")
                    result = sh(["objcopy", "-O", "binary", "-j", ".rodata", str(elf), str(dst)])
                    return dst.read_bytes() if result.returncode == 0 and dst.is_file() else b""
                base_blob = section_bytes(base_root, "base")
                now_blob = section_bytes(ROOT, "current")
                first = next((i for i, (a, b) in enumerate(zip(base_blob, now_blob)) if a != b), None)
                print(f"I1 .rodata sizes: base={len(base_blob)} candidate={len(now_blob)}", flush=True)
                print(f"I1 .rodata first differing offset: {first}", flush=True)
                if first is not None:
                    lo, hi = max(0, first - 16), first + 48
                    print("I1 .rodata base bytes:", base_blob[lo:hi].hex(), flush=True)
                    print("I1 .rodata candidate bytes:", now_blob[lo:hi].hex(), flush=True)
                elif len(base_blob) != len(now_blob):
                    print("I1 .rodata common prefix is identical; section length differs.", flush=True)
            report("default .text and .data identical to current main base",
                   "PASS" if sec_now[".text"] == sec_base[".text"] and sec_now[".data"] == sec_base[".data"] else "FAIL",
                   ".text " + sec_now[".text"][:12])
            report("default .rodata identical to current main base",
                   "PASS" if sec_now[".rodata"] == sec_base[".rodata"] else "FAIL")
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
