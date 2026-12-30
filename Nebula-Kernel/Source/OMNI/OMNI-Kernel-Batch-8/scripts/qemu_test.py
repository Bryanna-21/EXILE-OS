#!/usr/bin/env python3
"""QEMU boot tests for the Batch 8 kernel.

For each case: build the kernel variant (scripts/build.sh --test-exit), wrap it in a GRUB ISO,
boot it under qemu-system-x86_64 with the serial port on stdio and isa-debug-exit, then check
the exit status and compare the serial transcript with tests/expected/<case>.txt.

NOTHING IS REPORTED AS PASSED UNLESS QEMU ACTUALLY BOOTED THE IMAGE. If qemu-system-x86_64 or
grub-mkrescue (with xorriso/mtools) is missing, every case is reported "NOT RUN" and the exit
status is 3. A build failure is a failure, never a skip.

usage: qemu_test.py [--cases base,ring3,...] [--out DIR] [--timeout SECONDS] [--disk IMAGE]
       qemu_test.py --selftest      # checks the transcript matcher only; boots nothing
Environment: OMNI8_QEMU (default qemu-system-x86_64), OMNI8_GRUB_MKRESCUE (default
grub-mkrescue, then grub2-mkrescue).
Exit status: 0 every selected case passed, 1 a case failed, 2 usage error, 3 NOT RUN.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
EXPECT_DIR = os.path.join(ROOT, "tests", "expected")
PASS_STATUS, FAIL_STATUS = 33, 35  # isa-debug-exit: (value << 1) | 1 for 0x10 and 0x11
CASES = {
    "base": ("base", PASS_STATUS),
    "ata-pio": ("ata-pio-test", PASS_STATUS),
    "ring3": ("ring3", PASS_STATUS),
    "preempt": ("preempt", PASS_STATUS),
    "nebula-runtime": ("nebula-runtime", PASS_STATUS),
    "nebula-spawn": ("nebula-spawn", PASS_STATUS),
    "nebula-supervision": ("nebula-supervision", PASS_STATUS),
    "nebula-graceful-stop": ("nebula-graceful-stop", PASS_STATUS),
    "nebula-multi-service": ("nebula-multi-service", PASS_STATUS),
    "ring3-fault": ("ring3-fault", FAIL_STATUS),
    "trap-fault": ("trap-fault", FAIL_STATUS),
    "magic-fault": ("magic-fault", FAIL_STATUS),
    "cpu-fault": ("cpu-fault", FAIL_STATUS),
    "native-init": ("native-init", PASS_STATUS),
    "native-rootfs": ("native-rootfs", PASS_STATUS),
    "native-spawn": ("native-spawn", PASS_STATUS),
    "native-supervision": ("native-supervision", PASS_STATUS),
}
QEMU_ARGS = ["-machine", "pc", "-accel", "tcg", "-cpu", "qemu64", "-m", "128M", "-boot", "d",
             "-display", "none", "-serial", "stdio", "-monitor", "none", "-no-reboot",
             "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04"]


def parse_expected(text):
    """Returns (mode, lines, forbidden). mode is 'exact' or 'contains'."""
    mode, lines, forbid = "exact", [], []
    for raw in text.splitlines():
        if not raw.strip() or raw.startswith("#") and raw.strip() != "# CONTAINS":
            continue
        if raw.strip() == "# CONTAINS":
            mode = "contains"
        elif raw.startswith("FORBID "):
            forbid.append(raw[len("FORBID "):])
        else:
            lines.append(raw)
    return mode, lines, forbid


def line_ok(expected, actual):
    if expected.startswith("~"):
        return re.fullmatch(expected[1:], actual) is not None
    return expected == actual


def compare(transcript, expected_text):
    """Returns a list of problems (empty means the transcript matches)."""
    mode, lines, forbid = parse_expected(expected_text)
    got = [l.rstrip("\r") for l in transcript.splitlines()]
    problems = []
    for f in forbid:
        if any(f == g or g.startswith(f) for g in got):
            problems.append(f"forbidden line present: {f!r}")
    if mode == "exact":
        seq = [g for g in got if not g.startswith("OMNI8 INFO:")]
        for i, e in enumerate(lines):
            if i >= len(seq):
                problems.append(f"transcript ended early: expected line {i + 1} {e!r}")
                break
            if not line_ok(e, seq[i]):
                problems.append(f"line {i + 1}: expected {e!r}, got {seq[i]!r}")
                break
        else:
            if len(seq) > len(lines):
                problems.append(f"unexpected extra line after the expected transcript: {seq[len(lines)]!r}")
    else:
        pos = 0
        for e in lines:
            while pos < len(got) and not line_ok(e, got[pos]):
                pos += 1
            if pos == len(got):
                problems.append(f"expected line not found in order: {e!r}")
                break
            pos += 1
    return problems


def selftest():
    base = open(os.path.join(EXPECT_DIR, "base.txt")).read()
    mode, lines, _ = parse_expected(base)
    good = "\n".join(l.replace("~", "") if not l.startswith("~") else "OMNI8 MEM: map parsed regions=5 usable_ranges=2" for l in lines)
    good = good.replace("OMNI8 GDT: loaded", "OMNI8 INFO: free_frames=1 ram_top=0x8000000\nOMNI8 GDT: loaded")
    checks = []

    def case(name, ok):
        checks.append(ok)
        print(("PASS " if ok else "FAIL ") + name)

    case("matcher accepts a correct transcript (INFO lines ignored)", compare(good, base) == [])
    case("matcher rejects a missing line", compare(good.replace("OMNI8 TIMER: ticks ok\n", ""), base) != [])
    case("matcher rejects a reordered transcript",
         compare(good.replace("OMNI8 GDT: loaded\nOMNI8 TSS: loaded", "OMNI8 TSS: loaded\nOMNI8 GDT: loaded"), base) != [])
    case("matcher rejects extra output after PASS", compare(good + "\nOMNI8 surprise", base) != [])
    case("matcher rejects a wrong regex field", compare(good.replace("regions=5", "regions=x"), base) != [])
    case("matcher rejects an empty transcript", compare("", base) != [])
    fatal = open(os.path.join(EXPECT_DIR, "trap-fault.txt")).read()
    ok = ("OMNI8 IDT: loaded\nOMNI8 FATAL EXCEPTION vector=6 name=#UD invalid opcode err=0x0000000000000000\n"
          "OMNI8   rip=0x0\nOMNI8 FAIL: unexpected exception\n")
    case("fault matcher accepts a correct fatal report", compare(ok, fatal) == [])
    case("fault matcher rejects a transcript that reports PASS", compare(ok + "OMNI8 TEST PASS\n", fatal) != [])
    case("fault matcher rejects the wrong vector", compare(ok.replace("vector=6", "vector=13"), fatal) != [])
    bad = checks.count(False)
    print(f"qemu_test selftest: {len(checks) - bad} passed, {bad} failed (matcher only; no kernel was booted)")
    return 1 if bad else 0


def find_tools():
    qemu = os.environ.get("OMNI8_QEMU") or shutil.which("qemu-system-x86_64")
    grub = os.environ.get("OMNI8_GRUB_MKRESCUE") or shutil.which("grub-mkrescue") or shutil.which("grub2-mkrescue")
    missing = []
    if not qemu:
        missing.append("qemu-system-x86_64")
    if not grub:
        missing.append("grub-mkrescue")
    elif not shutil.which("xorriso"):
        missing.append("xorriso")
    return qemu, grub, missing


def run_case(name, qemu, grub, out, timeout, disk_image=None):
    variant, want_status = CASES[name]
    work = os.path.join(out, name)
    os.makedirs(work, exist_ok=True)
    build_cmd = [os.path.join(HERE, "build.sh"), "--variant", variant, "--test-exit", "--out", os.path.join(work, "build")]
    target = os.environ.get("OMNI8_TARGET")
    if target:
        build_cmd.extend(["--target", target])
    build = subprocess.run(build_cmd, capture_output=True, text=True)
    if build.returncode != 0:
        return "FAIL", f"build failed:\n{build.stderr[-2000:]}"
    elf = os.path.join(work, "build", "kernel.elf")
    stage = os.path.join(work, "iso-root")
    os.makedirs(os.path.join(stage, "boot", "grub"), exist_ok=True)
    shutil.copy(elf, os.path.join(stage, "boot", "omni8.elf"))
    grub_cfg = open(os.path.join(ROOT, "boot", "grub.cfg")).read()
    if name in ("native-init", "native-rootfs", "native-spawn", "native-supervision", "nebula-spawn", "nebula-supervision", "nebula-graceful-stop", "nebula-multi-service"):
        fixture = os.path.join(ROOT, "tests", "fixtures")
        repo_root = os.path.abspath(os.path.join(ROOT, "../../../../"))
        init_obj = os.path.join(work, "omni-init.o")
        init_elf = os.path.join(work, "omni-init.elf")
        if name == "native-rootfs":
            init_source = os.path.join(repo_root, "Userland", "Boot", "init.S")
            init_linker = os.path.join(repo_root, "Userland", "Boot", "userland.ld")
        else:
            init_source = os.path.join(
                fixture,
                "omni-init-b16.S" if name == "native-init" else
                ("omni-init-b18.S" if name == "native-supervision" else
                 ("nebula-init.S" if name == "nebula-spawn" else
                  ("nebula-init-supervision.S" if name == "nebula-supervision" else
                   ("nebula-init-graceful.S" if name == "nebula-graceful-stop" else
                    ("nebula-init-multi.S" if name == "nebula-multi-service" else "omni-init.S"))))))
            init_linker = os.path.join(fixture, "omni-init.ld")
        assemble = subprocess.run(
            ["gcc", "-m64", "-c", "-ffreestanding", "-fno-pie", init_source, "-o", init_obj],
            capture_output=True, text=True,
        )
        if assemble.returncode != 0:
            return "FAIL", f"init fixture assembly failed:\n{assemble.stderr[-2000:]}"
        link = subprocess.run(
            ["ld", "-nostdlib", "-static", "--build-id=none", "-z", "max-page-size=4096",
             "-T", init_linker, "-o", init_elf, init_obj],
            capture_output=True, text=True,
        )
        if link.returncode != 0:
            return "FAIL", f"init fixture link failed:\n{link.stderr[-2000:]}"
        shutil.copy(init_elf, os.path.join(stage, "boot", "omni-init.elf"))

        if name == "nebula-multi-service":
            modules = [
                ("network", "nebula-network.S"),
                ("middleware", "nebula-middleware.S"),
                ("app", "nebula-app.S"),
            ]
            module_commands = ""
            for module_name, source_name in modules:
                child_obj = os.path.join(work, module_name + ".o")
                child_elf = os.path.join(work, module_name + ".elf")
                assemble_child = subprocess.run(
                    ["gcc", "-m64", "-c", "-ffreestanding", "-fno-pie",
                     os.path.join(fixture, source_name), "-o", child_obj],
                    capture_output=True, text=True,
                )
                if assemble_child.returncode != 0:
                    return "FAIL", "service fixture assembly failed: " + assemble_child.stderr[-2000:]
                link_child = subprocess.run(
                    ["ld", "-nostdlib", "-static", "--build-id=none", "-z", "max-page-size=4096",
                     "-T", os.path.join(fixture, "omni-child.ld"), "-o", child_elf, child_obj],
                    capture_output=True, text=True,
                )
                if link_child.returncode != 0:
                    return "FAIL", "service fixture link failed: " + link_child.stderr[-2000:]
                shutil.copy(child_elf, os.path.join(stage, "boot", module_name + ".elf"))
                module_commands += "    module /boot/" + module_name + ".elf " + module_name + "\n"
            grub_cfg = grub_cfg.replace(
                "    boot",
                "    module /boot/omni-init.elf omni-init\n" + module_commands + "    boot",
            )
        elif name in ("native-spawn", "native-supervision", "nebula-spawn", "nebula-supervision", "nebula-graceful-stop"):
            child_source = "omni-service.S" if name == "native-supervision" else ("nebula-service.S" if name == "nebula-supervision" else ("nebula-service-graceful.S" if name == "nebula-graceful-stop" else "omni-child.S"))
            child_module = "omni-service" if name in ("native-supervision", "nebula-supervision", "nebula-graceful-stop") else "omni-child"
            child_obj = os.path.join(work, "omni-child.o")
            child_elf = os.path.join(work, child_module + ".elf")
            assemble_child = subprocess.run(
                ["gcc", "-m64", "-c", "-ffreestanding", "-fno-pie",
                 os.path.join(fixture, child_source), "-o", child_obj],
                capture_output=True, text=True,
            )
            if assemble_child.returncode != 0:
                return "FAIL", f"child fixture assembly failed:\n{assemble_child.stderr[-2000:]}"
            link_child = subprocess.run(
                ["ld", "-nostdlib", "-static", "--build-id=none", "-z", "max-page-size=4096",
                 "-T", os.path.join(fixture, "omni-child.ld"), "-o", child_elf, child_obj],
                capture_output=True, text=True,
            )
            if link_child.returncode != 0:
                return "FAIL", f"child fixture link failed:\n{link_child.stderr[-2000:]}"
            shutil.copy(child_elf, os.path.join(stage, "boot", child_module + ".elf"))
            grub_cfg = grub_cfg.replace(
                "    boot",
                "    module /boot/omni-init.elf omni-init\n"
                f"    module /boot/{child_module}.elf {child_module}\n"
                "    boot",
            )
        else:
            grub_cfg = grub_cfg.replace(
                "    boot",
                "    module /boot/omni-init.elf omni-init\n    boot",
            )
    if name in ("native-init", "native-rootfs", "native-spawn", "native-supervision", "nebula-spawn", "nebula-supervision", "nebula-graceful-stop", "nebula-multi-service") and "module /boot/omni-init.elf omni-init" not in grub_cfg:
        return "FAIL", "native-init module command missing from generated GRUB configuration"
    with open(os.path.join(stage, "boot", "grub", "grub.cfg"), "w") as config:
        config.write(grub_cfg)
    iso = os.path.join(work, "omni8.iso")
    mk = subprocess.run([grub, "-o", iso, stage], capture_output=True, text=True)
    if mk.returncode != 0:
        return "FAIL", f"grub-mkrescue failed:\n{mk.stderr[-2000:]}"
    cmd = [qemu, *QEMU_ARGS, "-cdrom", iso]
    if name in ("ata-pio", "native-rootfs"):
        if not disk_image:
            return "FAIL", f"{name} requires --disk with the real Nebula rootfs image"
        if not os.path.isfile(disk_image) or os.path.getsize(disk_image) == 0:
            return "FAIL", f"provided FAT32 disk image is missing or empty: {disk_image}"
        disk = os.path.abspath(disk_image)
        cmd.extend(["-drive", f"file={disk},format=raw,if=none,id=nebula-rootfs", "-device", "ide-hd,drive=nebula-rootfs,bus=ide.0,unit=0"])
    try:
        if name == "native-rootfs":
            proc = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            time.sleep(2)
            proc.stdin.write(b"cat /etc/os-release\\n")
            proc.stdin.flush()
            time.sleep(0.5)
            proc.stdin.write(b"exit\\n")
            proc.stdin.flush()
            proc.stdin.close()
            proc.stdin = None
            try:
                serial_bytes, _ = proc.communicate(timeout=timeout)
            except subprocess.TimeoutExpired:
                proc.kill()
                serial_bytes, _ = proc.communicate()
                raise subprocess.TimeoutExpired(cmd, timeout, output=serial_bytes)
            status, serial, timed_out = proc.returncode, serial_bytes.decode("utf-8", "replace"), False
        else:
            r = subprocess.run(cmd, capture_output=True, text=False, timeout=timeout)
            status, serial, timed_out = r.returncode, r.stdout.decode("utf-8", "replace"), False
    except subprocess.TimeoutExpired as ex:
        status, serial, timed_out = None, (ex.stdout or b"").decode("utf-8", "replace") if isinstance(ex.stdout, bytes) else (ex.stdout or ""), True
    with open(os.path.join(work, "serial.txt"), "w") as f:
        f.write(serial)
    with open(os.path.join(work, "command.txt"), "w") as f:
        f.write(" ".join(cmd) + f"\nexit status: {status}\n")
    problems = []
    if timed_out:
        problems.append(f"timed out after {timeout}s")
    elif status != want_status:
        problems.append(f"exit status {status}, expected {want_status}")
    problems += compare(serial, open(os.path.join(EXPECT_DIR, name + ".txt")).read())
    if not problems:
        return "PASS", f"exit status {status}"
    # Include serial and instruction diagnostics in CI output so kernel faults remain
    # actionable after the runner's temporary artifact directory expires.
    detail = "; ".join(problems) + "\nserial tail:\n" + serial[-6000:]
    rip_match = re.search(r"rip=0x([0-9a-fA-F]+)", serial)
    if rip_match and shutil.which("objdump"):
        rip = int(rip_match.group(1), 16)
        dis = subprocess.run(
            ["objdump", "-d", f"--start-address={max(0, rip - 24):#x}",
             f"--stop-address={rip + 24:#x}", elf],
            capture_output=True, text=True,
        )
        if dis.returncode == 0:
            detail += "\nnearby disassembly:\n" + dis.stdout[-3000:]
    return "FAIL", detail


def main():
    args = sys.argv[1:]
    if "--selftest" in args:
        return selftest()
    names, out, timeout, disk_image = [n for n in CASES if n not in ("ata-pio", "native-rootfs")], None, 60, None
    i = 0
    while i < len(args):
        if args[i] == "--cases" and i + 1 < len(args):
            names = args[i + 1].split(","); i += 2
        elif args[i] == "--out" and i + 1 < len(args):
            out = args[i + 1]; i += 2
        elif args[i] == "--timeout" and i + 1 < len(args):
            timeout = int(args[i + 1]); i += 2
        elif args[i] == "--disk" and i + 1 < len(args):
            disk_image = args[i + 1]; i += 2
        else:
            print(__doc__); return 2
    unknown = [n for n in names if n not in CASES]
    if unknown:
        print("unknown case(s): " + ",".join(unknown)); return 2
    qemu, grub, missing = find_tools()
    if missing:
        for n in names:
            print(f"NOT RUN {n}: missing {', '.join(missing)}")
        print("qemu_test: NOT RUN (no kernel was booted; this is not a pass)")
        return 3
    out = out or tempfile.mkdtemp(prefix="omni8-qemu.")
    failed = 0
    for n in names:
        res, detail = run_case(n, qemu, grub, out, timeout, disk_image)
        print(f"{res} {n}: {detail}")
        failed += res != "PASS"
    print(f"qemu_test: {len(names) - failed} passed, {failed} failed; artifacts in {out}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
