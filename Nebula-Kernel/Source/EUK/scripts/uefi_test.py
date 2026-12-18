#!/usr/bin/env python3
"""Mission U1: QEMU + OVMF boot matrix for the EUK UEFI path.

Every case builds an ESP image with scripts/uefi_image.py, boots it under OVMF (TCG, no KVM) and
asserts on the COM1 transcript and QEMU's isa-debug-exit status (33 = EUK BOOT_OK, 35 = failure).
A launched EFI application alone is never success: the success cases require the kernel's own
validation lines and BOOT_OK after ExitBootServices.

Firmware: EUK_OVMF_CODE / EUK_OVMF_VARS, else the usual distribution paths. With none found the
suite prints SKIP and exits 0 unless EUK_REQUIRE_OVMF=1. Logs are kept in --logs (default
build/uefi-logs). Run: python3 scripts/uefi_test.py [--logs DIR]
"""
import argparse, os, pathlib, shutil, subprocess, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import uefi_image  # noqa: E402

CODE_PATHS = ["/usr/share/OVMF/OVMF_CODE_4M.fd", "/usr/share/OVMF/OVMF_CODE.fd",
              "/usr/share/edk2/ovmf/OVMF_CODE.fd", "/usr/share/edk2/x64/OVMF_CODE.4m.fd",
              "/usr/share/qemu/OVMF_CODE.fd"]
VARS_PATHS = ["/usr/share/OVMF/OVMF_VARS_4M.fd", "/usr/share/OVMF/OVMF_VARS.fd",
              "/usr/share/edk2/ovmf/OVMF_VARS.fd", "/usr/share/edk2/x64/OVMF_VARS.4m.fd",
              "/usr/share/qemu/OVMF_VARS.fd"]


def find(env, paths):
    v = os.environ.get(env)
    if v:
        return pathlib.Path(v)
    for p in paths:
        if pathlib.Path(p).exists():
            return pathlib.Path(p)
    return None


def qemu_run(img, code, varsfile, machine="q35", extra=(), timeout=150):
    cmd = ["qemu-system-x86_64", "-machine", machine, "-accel", "tcg", "-cpu", "qemu64", "-m", "256M",
           "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={code}",
           "-drive", f"if=pflash,format=raw,unit=1,file={varsfile}",
           "-drive", f"format=raw,file={img}", "-display", "none", "-serial", "stdio", "-monitor", "none",
           "-no-reboot", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04", *extra]
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        return r.returncode, r.stdout.replace("\r", "")
    except subprocess.TimeoutExpired as e:
        out = e.stdout.decode(errors="replace") if isinstance(e.stdout, bytes) else (e.stdout or "")
        return "timeout", out.replace("\r", "")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--logs", type=pathlib.Path, default=ROOT / "build" / "uefi-logs")
    a = ap.parse_args()
    code, vars_tpl = find("EUK_OVMF_CODE", CODE_PATHS), find("EUK_OVMF_VARS", VARS_PATHS)
    if not (code and vars_tpl and shutil.which("qemu-system-x86_64")):
        print("SKIP: OVMF firmware or qemu-system-x86_64 not found (set EUK_OVMF_CODE / EUK_OVMF_VARS)")
        if os.environ.get("EUK_REQUIRE_OVMF") == "1":
            sys.exit(1)
        return
    a.logs.mkdir(parents=True, exist_ok=True)
    work = pathlib.Path(tempfile.mkdtemp(prefix="euk-uefi-"))
    env_build = dict(os.environ)

    def build_kernel(name, *flags):
        out = work / name
        out.mkdir()
        subprocess.run([sys.executable, str(ROOT / "scripts/build.py"), "--output", str(out), "--test-exit", *flags],
                       check=True, env=env_build, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return out / "euk.elf"

    uefi_elf = build_kernel("k-uefi", "--uefi")
    plain_elf = build_kernel("k-plain")  # default Multiboot-only image: no UEFI entry note
    loaders = {v: uefi_image.build_loader(work / f"L-{v}", v) for v in uefi_image.VARIANTS}

    results = []

    def case(name, loader, kernel_bytes=None, kernel=None, machine="q35", extra=(), expect_exit=33,
             must=(), must_not=(), ordered=(), timeout=150, no_kernel=False):
        kfile = None
        if not no_kernel:
            kfile = work / f"{name}.elf"
            data = kernel_bytes if kernel_bytes is not None else (kernel or uefi_elf).read_bytes()
            kfile.write_bytes(data)
        img = work / f"{name}.img"
        uefi_image.make_image(loaders[loader], kfile, img)
        v = work / f"{name}.vars"
        shutil.copyfile(vars_tpl, v)
        rc, out = qemu_run(img, code, v, machine, extra, timeout)
        log = "\n".join(l for l in out.split("\n") if "EUK" in l) + f"\nqemu-exit={rc}\n"
        (a.logs / f"{name}.log").write_text(log)
        problems = []
        if rc != expect_exit:
            problems.append(f"exit {rc}, expected {expect_exit}")
        for m in must:
            if m not in out:
                problems.append(f"missing: {m}")
        for m in must_not:
            if m in out:
                problems.append(f"unexpected: {m}")
        pos = 0
        for m in ordered:
            i = out.find(m, pos)
            if i < 0:
                problems.append(f"out of order or missing: {m}")
                break
            pos = i + len(m)
        results.append((name, problems))
        print(("PASS " if not problems else "FAIL ") + name + ("" if not problems else ": " + "; ".join(problems)),
              flush=True)

    boot_seq = [
        "EUK-UEFI: EXILE UEFI loader start", "EUK-UEFI: kernel file found", "EUK-UEFI: ELF validated loads=3",
        "EUK-UEFI: kernel segments loaded and verified", "EUK-UEFI: memory map acquired",
        "EUK-UEFI: BootInfo v1 built", "EUK-UEFI: ExitBootServices ok", "EUK-UEFI: jumping to EUK UEFI entry",
        "EUK: UEFI entry adapter reached", "EUK: UEFI BootInfo v1 validated", "EUK: UEFI kernel=",
        "EUK: UEFI physical memory reserved", "EUK: physical frame allocator ready", "EUK BOOT_OK"]

    # ---- success paths ---------------------------------------------------------------------
    case("boot-q35-gop", "release", machine="q35", ordered=boot_seq,
         must=["EUK-UEFI: GOP framebuffer base=", "EUK: UEFI framebuffer paddr=", "EUK: UEFI ACPI RSDP=", "signature ok"],
         must_not=["EUK FAIL", "EUK-UEFI: FAIL"])
    case("boot-pc-i440fx", "release", machine="pc", ordered=boot_seq, must_not=["EUK FAIL", "EUK-UEFI: FAIL"])
    case("boot-no-gop", "release", machine="q35", extra=("-vga", "none"), ordered=boot_seq,
         must=["EUK: UEFI framebuffer absent"], must_not=["EUK FAIL", "EUK-UEFI: GOP framebuffer base="])
    case("boot-test-exit-loader", "test-exit", ordered=boot_seq, must_not=["EUK FAIL", "EUK-UEFI: FAIL"])
    case("stale-memory-map-key", "stale-key", ordered=[
        "FAULT INJECTION: allocating after GetMemoryMap", "ExitBootServices rejected a stale map key",
        "memory map acquired attempt=2", "ExitBootServices ok attempts=2", "EUK: UEFI BootInfo v1 validated", "EUK BOOT_OK"],
         must_not=["EUK-UEFI: FAIL", "EUK FAIL"])

    # ---- failure paths: the loader must refuse before ExitBootServices and never reach the kernel
    refused = ["ExitBootServices ok", "jumping to EUK", "EUK: UEFI entry adapter", "EUK BOOT_OK"]
    good = uefi_elf.read_bytes()
    mal = bytearray(good); mal[0] = 0x7E
    case("elf-bad-magic", "test-exit", kernel_bytes=bytes(mal), expect_exit=35,
         must=["EUK-UEFI: FAIL: elf: bad ELF magic"], must_not=refused)
    case("elf-truncated", "test-exit", kernel_bytes=good[:100], expect_exit=35,
         must=["EUK-UEFI: FAIL: elf:"], must_not=refused)
    case("elf-tiny", "test-exit", kernel_bytes=good[:10], expect_exit=35,
         must=["EUK-UEFI: FAIL: elf: file shorter than an ELF header"], must_not=refused)
    wrong = bytearray(good); wrong[18] = 183  # AArch64
    case("elf-wrong-machine", "test-exit", kernel_bytes=bytes(wrong), expect_exit=35,
         must=["EUK-UEFI: FAIL: elf: not x86-64"], must_not=refused)
    dyn = bytearray(good); dyn[16] = 3
    case("elf-not-executable", "test-exit", kernel_bytes=bytes(dyn), expect_exit=35,
         must=["EUK-UEFI: FAIL: elf: not a static executable"], must_not=refused)
    case("elf-unsupported-multiboot-only-kernel", "test-exit", kernel=plain_elf, expect_exit=35,
         must=["EUK-UEFI: FAIL: elf: kernel has no EUK UEFI entry note"], must_not=refused)
    case("kernel-file-missing", "test-exit", no_kernel=True, expect_exit=35,
         must=["EUK-UEFI: FAIL: kernel: \\EUK\\KERNEL.ELF not found"], must_not=refused)
    case("memory-map-invalid-descriptor-size", "bad-map", expect_exit=35,
         must=["FAULT INJECTION: corrupting the descriptor size", "EUK-UEFI: FAIL: memmap: descriptor size out of range",
               "EUK-UEFI: free kernel image pages"], must_not=refused)
    case("allocation-failure-kernel-range", "alloc-collision", expect_exit=35,
         must=["FAULT INJECTION: pre-allocating the kernel range",
               "EUK-UEFI: FAIL: load: kernel physical range not available", "EUK-UEFI: free fault squatter"],
         must_not=refused + ["kernel segments loaded"])
    case("kernel-rejects-corrupt-bootinfo", "bad-bootinfo", expect_exit=35,
         ordered=["FAULT INJECTION: corrupting BootInfo.total_size after validation", "ExitBootServices ok",
                  "EUK: UEFI entry adapter reached", "EUK FAIL: uefi boot info validation"],
         must_not=["EUK BOOT_OK", "physical memory reserved"])
    # Release loader (no test-exit): a refusal returns an error status to the firmware, which then
    # keeps running, so QEMU does not exit by itself; the FAIL line is the evidence.
    case("release-loader-returns-status-on-failure", "release", kernel=plain_elf, expect_exit="timeout",
         must=["EUK-UEFI: FAIL: elf: kernel has no EUK UEFI entry note"], must_not=refused, timeout=45)

    failed = [n for n, p in results if p]
    print(f"\nUEFI matrix: {len(results) - len(failed)}/{len(results)} passed; logs in {a.logs}")
    shutil.rmtree(work, ignore_errors=True)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
