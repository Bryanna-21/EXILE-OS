#!/usr/bin/env python3
"""U4 runtime tests on real QEMU/GRUB boots (nothing simulated). Checks that the IDT/GDT/TSS load in the
high-half kernel only after a live-page-table preflight, that int3 round-trips, that each deliberate
kernel fault is reported with the correct named cause, and that the default, plain high-half and
U3 images are unaffected. Exits non-zero on any failed expectation."""
import os, pathlib, re, subprocess, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
qemu = os.environ.get("EUK_QEMU", "qemu-system-x86_64")
grub = os.environ.get("EUK_GRUB", "grub-mkrescue")
work = pathlib.Path(os.environ.get("EUK_U4_WORK") or tempfile.mkdtemp(prefix="u4qemu-"))
work.mkdir(parents=True, exist_ok=True)
failures = []
HH = 0xFFFFFFFF80000000


def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + detail) if (detail and not ok) else ""), flush=True)
    if not ok:
        failures.append(name)


def build(case, *args):
    out = work / case
    r = subprocess.run([sys.executable, str(ROOT / "scripts/build.py"), "--output", str(out), *args],
                       cwd=ROOT, capture_output=True, text=True)
    (work / (case + ".build.log")).write_text(r.stdout + r.stderr)
    return out / "euk.elf", r


def boot(case, elf, dlog=None, timeout=90):
    stage = work / case / "iso-root"
    (stage / "boot/grub").mkdir(parents=True, exist_ok=True)
    (stage / "boot/euk.elf").write_bytes(elf.read_bytes())
    (stage / "boot/grub/grub.cfg").write_text('set timeout=0\nset default=0\nmenuentry "EUK U4" {\n multiboot /boot/euk.elf\n boot\n}\n')
    iso = work / case / "euk.iso"
    subprocess.run([grub, "-o", str(iso), str(stage)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    cmd = [qemu, "-machine", "q35", "-accel", "tcg", "-cpu", "qemu64", "-m", "256M", "-cdrom", str(iso), "-boot", "d",
           "-display", "none", "-serial", "stdio", "-monitor", "none", "-no-reboot",
           "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04"]
    if dlog:
        cmd += ["-d", "int,cpu_reset", "-D", str(dlog)]
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        out, code = r.stdout, r.returncode
    except subprocess.TimeoutExpired as e:
        out, code = (e.stdout.decode() if isinstance(e.stdout, bytes) else (e.stdout or "")), "timeout"
    (work / (case + ".serial.log")).write_text(out)
    return out, code


def ordered(out, items):
    pos = 0
    for m in items:
        i = out.find(m, pos)
        if i < 0:
            return m
        pos = i + len(m)
    return None



U2 = ["EUK: U2 CR3 switched", "EUK: U2 active state verified", "EUK: U2 probes ok"]
U4 = ["EUK: U4 preflight ok objects=7 ", "EUK: U4 IDT/GDT/TSS loaded in the high half", "EUK: U4 breakpoint returned",
      "EUK: U4 selftest ok", "EUK: U3 selftest ok"]

# 1. positive
elf, r = build("u4", "--high-half", "--u4", "--test-exit")
check("--high-half --u4 builds", r.returncode == 0, (r.stdout + r.stderr)[-500:])
if r.returncode == 0:
    out, code = boot("u4", elf)
    miss = ordered(out, U2 + U4[:3])
    check("U2 activation, U4 preflight, IDT load, int3 return, in order", miss is None, f"missing {miss!r}; tail={out[-500:]!r}")
    check("no fault report on the clean path", "EUK: U4 fault" not in out, out[-300:])
    check("U4 and U3 self-tests both completed",
          "EUK: U4 selftest ok" in out and "EUK: U3 selftest ok" in out, out[-500:])
    check("QEMU exit code 33 (isa-debug-exit success)", code == 33, f"exit={code}")

# 2. fault probes: each must be fatal and name the right cause
PROBES = {
    "text_write": ("cause=write-to-text region=kernel-text", 0x3),
    "rodata_write": ("cause=write-to-read-only region=kernel-rodata", 0x3),
    "data_exec": ("cause=execute-non-executable region=kernel-data", 0x11),
    "null": ("cause=null-dereference region=null-page", 0x0),
    "gp": ("cause=general-protection", None),
    "boot_overflow": ("cause=stack-overflow region=boot-stack-guard", None),
}
for name, (expect, err) in PROBES.items():
    elf, r = build("p_" + name, "--high-half", "--u4", "--test-exit", "--u4-probe", name)
    if r.returncode != 0:
        check(f"probe {name} builds", False, (r.stdout + r.stderr)[-400:])
        continue
    out, code = boot("p_" + name, elf, dlog=work / f"p_{name}.int.log")
    check(f"probe {name}: reached after preflight and breakpoint", ordered(out, U2 + U4[:3] + [f"EUK: U4 probe {name}"]) is None, out[-300:])
    check(f"probe {name}: diagnosis names '{expect}'", expect in out, out[-400:])
    check(f"probe {name}: fatal (no selftest ok, no BOOT_OK, exit != 33)", "U4 selftest ok" not in out and "EUK BOOT_OK" not in out and code != 33, f"exit={code}")
    if err is not None:
        log = (work / f"p_{name}.int.log").read_text() if (work / f"p_{name}.int.log").exists() else ""
        first = re.search(r"v=0e e=([0-9a-f]{4}) ", log)
        check(f"probe {name}: hardware first fault is #PF error {err:#x}", bool(first) and int(first[1], 16) == err, log[:200] or "no -d int log")

# 3. regressions
elf, r = build("u3", "--high-half", "--u3", "--test-exit")
if r.returncode == 0:
    out, code = boot("u3", elf)
    check("U3-only high-half unchanged (no U4 output, selftest ok)", "EUK: U4" not in out and "EUK: U3 selftest ok" in out and code == 33, out[-300:])
else:
    check("U3 high-half builds", False, (r.stdout + r.stderr)[-400:])
elf, r = build("hh_plain", "--high-half", "--test-exit")
if r.returncode == 0:
    out, code = boot("hh_plain", elf)
    check("plain high-half unchanged", ordered(out, U2) is None and "EUK: U4" not in out and code == 33, out[-300:])
else:
    check("plain high-half builds", False, (r.stdout + r.stderr)[-400:])
elf, r = build("default", "--test-exit")
if r.returncode == 0:
    out, code = boot("default", elf)
    check("default kernel still reaches EUK BOOT_OK", "EUK BOOT_OK" in out and "U4" not in out and code == 33, out[-300:])
else:
    check("default kernel builds", False, (r.stdout + r.stderr)[-400:])
elf, r = build("traps", "--traps", "--test-exit")
if r.returncode == 0:
    out, code = boot("traps", elf)
    check("--traps (identity-mapped C2 path) still runs its selftest", "EUK: breakpoint returned" in out and "U4" not in out, out[-300:])
else:
    check("--traps builds", False, (r.stdout + r.stderr)[-400:])
for args, msg in ((["--u4"], "requires --high-half"), (["--high-half", "--u4-probe", "null"], "requires --u4"),
                  (["--high-half", "--traps"], "cannot be combined"), (["--high-half", "--u4", "--hh-fault", "text_write"], "cannot be combined")):
    _, r = build("rej", *args)
    check(f"{' '.join(args)} is rejected", r.returncode != 0 and msg in (r.stdout + r.stderr))

print(f"logs: {work}")
if failures:
    print("U4 QEMU FAIL:", ", ".join(failures))
    sys.exit(1)
print("U4 QEMU: all runtime checks PASS")
