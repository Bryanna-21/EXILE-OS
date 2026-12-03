#!/usr/bin/env python3
"""Mission U1 validation: pinned kernel image, UEFI loader logic, handoff adapter and C/Rust ABI cross-check.

  1. uefi/tests/loader_core_test.c   ELF validation, EFI memory-map conversion, BootInfo, RSDP
                                     (ASan/UBSan when a sanitizer runtime exists)
  2. every loader variant compiles warning-free as a freestanding PE32+ EFI application
  3. src/uefi_boot.rs unit tests     the kernel-side bounded handoff reader
  4. BootInfo objects built by the C loader are validated by the kernel's own Rust code and must
     get the same verdict (bootinfo.rs + boot_foundation.rs + uefi_boot.rs)
  5. the real UEFI-capable kernel ELF (build.py --uefi) passes the loader's ELF validator
Boot-level behaviour (OVMF) is scripts/uefi_test.py.
"""
import os, pathlib, shutil, subprocess, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import uefi_image  # noqa: E402

# Do not silently downgrade the kernel build to an unpinned host target.
# build.py must enforce Rust 1.91.1 and x86_64-unknown-none for the ELF under test.
rustc = os.environ.get("EUK_HOST_RUSTC") or os.environ.get("EUK_RUSTC")
if not rustc and (os.name == "nt" or os.environ.get("MSYSTEM")):
    try:
        rustc = subprocess.run(
            ["rustup", "which", "--toolchain", "1.91.1-x86_64-pc-windows-gnu", "rustc"],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
        cygpath = shutil.which("cygpath")
        if cygpath:
            rustc = subprocess.run(
                [cygpath, "-u", rustc], check=True, capture_output=True, text=True,
            ).stdout.strip()
    except (FileNotFoundError, subprocess.CalledProcessError):
        rustc = "rustc"
if not rustc:
    rustc = "rustc"


def run(cmd, **kw):
    print("+", " ".join(str(c) for c in cmd), flush=True)
    subprocess.run([str(c) for c in cmd], check=True, **kw)


def rust_path(path):
    resolved = pathlib.Path(path).resolve()
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run(
            [cygpath, "-m", str(resolved)],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
    return resolved.as_posix()


def sanitizer_flags():
    probe = "int main(void){return 0;}"
    with tempfile.TemporaryDirectory() as d:
        source = pathlib.Path(d) / "sanitizer_probe.c"
        binary = pathlib.Path(d) / "sanitizer_probe"
        source.write_text(probe)
        for cc in ("gcc", "clang"):
            if not shutil.which(cc):
                continue
            flags = ["-fsanitize=address,undefined", "-fno-sanitize-recover=all"]
            built = subprocess.run([cc, *flags, str(source), "-o", str(binary)],
                                   capture_output=True, text=True)
            if built.returncode != 0:
                continue
            # A compiler accepting the flags does not prove its sanitizer runtime can start.
            ran = subprocess.run([str(binary)], capture_output=True, text=True)
            if ran.returncode == 0:
                return cc, flags
    return "clang", []


with tempfile.TemporaryDirectory(prefix="euk-u1-") as d:
    d = pathlib.Path(d)

    # 5 (prepared first): a real UEFI-capable kernel
    env = dict(os.environ)
    kdir = d / "kernel"
    kdir.mkdir()
    run([sys.executable, ROOT / "scripts/build.py", "--output", kdir, "--uefi"], env=env,
        stdout=subprocess.DEVNULL)

    # 1 + 5
    cc, san = sanitizer_flags()
    print(f"loader tests built with {cc} {' '.join(san) or '(no sanitizer runtime available)'}")
    blobs = d / "blobs"
    blobs.mkdir()
    test_bin = d / "loader_core_test"
    run([cc, "-std=c11", "-g", "-O1", "-Wall", "-Wextra", "-Werror", *san,
         ROOT / "uefi/tests/loader_core_test.c", ROOT / "uefi/loader_core.c", "-o", test_bin])
    run([test_bin, "--blobs", blobs, "--elf", kdir / "euk.elf"])

    # 2
    for variant in uefi_image.VARIANTS:
        efi = uefi_image.build_loader(d / f"pe-{variant}", variant)
        head = efi.read_bytes()[:2]
        assert head == b"MZ", variant
        print(f"PASS loader variant '{variant}': PE32+ EFI application, {efi.stat().st_size} bytes")

    # 3 + 4
    root = d / "root.rs"
    mods = {"memory": "src/memory.rs", "bootinfo": "src/bootinfo.rs", "range": "src/range.rs",
            "memmap_norm": "src/memmap_norm.rs", "boot_foundation": "src/boot_foundation.rs",
            "uefi_boot": "src/uefi_boot.rs"}
    text = "".join(f'#[path = "{ROOT / p}"]\npub mod {n};\n' for n, p in mods.items())
    text += f'#[path = "{ROOT / "uefi/tests/bootinfo_crosscheck.rs"}"]\nmod crosscheck;\n'
    root.write_text(text)
    t = d / "u1_rust_tests"
    run([rustc, "--edition=2024", "--test", root, "-o", t])
    run([t], env=dict(os.environ, EUK_BLOB_DIR=str(blobs)))

print("U1 host tests: OK")
