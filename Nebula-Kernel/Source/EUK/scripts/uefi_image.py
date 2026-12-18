#!/usr/bin/env python3
"""Mission U1: build the EUK UEFI loader (PE32+ via clang + lld-link) and a bootable GPT/ESP image.

    python3 scripts/uefi_image.py --kernel build/euk.elf --out build/uefi            # normal loader
    python3 scripts/uefi_image.py --kernel k.elf --out d --variant test-exit         # test loader

The loader is freestanding C (uefi/), kept apart from the kernel. Zig and the Rust UEFI target are
not available in the pinned toolchain; clang's x86_64-unknown-windows target plus lld-link produce a
standard PE32+ EFI application with no third-party code. The ESP image is a GPT disk with one
EFI System Partition (FAT32) holding \\EFI\\BOOT\\BOOTX64.EFI and \\EUK\\KERNEL.ELF, built with
mtools; no root privileges or loop devices are needed. Output is deterministic: GPT GUIDs and
timestamps are fixed and the loader build embeds no paths or dates.
"""
import argparse, hashlib, pathlib, shutil, struct, subprocess, sys, uuid, zlib

ROOT = pathlib.Path(__file__).resolve().parents[1]
UEFI = ROOT / "uefi"
CC = ["clang", "-target", "x86_64-unknown-windows", "-ffreestanding", "-fshort-wchar", "-mno-red-zone",
      "-fno-stack-protector", "-fno-pic", "-O2", "-std=c11", "-Wall", "-Wextra", "-Werror",
      "-Wno-unused-function", "-ffile-prefix-map=%s=." % ROOT]
VARIANTS = {
    "release": [],
    # Same loader, but reports failure on QEMU's isa-debug-exit port (35) instead of returning.
    "test-exit": ["-DEUK_UEFI_TEST_EXIT"],
    "stale-key": ["-DEUK_UEFI_TEST_EXIT", "-DEUK_FAULT_STALE_KEY"],
    "alloc-collision": ["-DEUK_UEFI_TEST_EXIT", "-DEUK_FAULT_ALLOC_COLLISION"],
    "bad-map": ["-DEUK_UEFI_TEST_EXIT", "-DEUK_FAULT_BAD_MAP"],
    "bad-bootinfo": ["-DEUK_UEFI_TEST_EXIT", "-DEUK_FAULT_BAD_BOOTINFO"],
}


import os
# Fixed FAT timestamps (1980-01-02) so images are byte-reproducible.
ENV = dict(os.environ, SOURCE_DATE_EPOCH="86400", TZ="UTC")


def run(cmd, **kw):
    subprocess.run([str(c) for c in cmd], check=True, env=ENV, **kw)


def build_loader(out: pathlib.Path, variant: str) -> pathlib.Path:
    out.mkdir(parents=True, exist_ok=True)
    defs = VARIANTS[variant]
    objs = []
    for src in ("main.c", "loader_core.c"):
        obj = out / (src[:-2] + ".o")
        run(CC + defs + ["-c", UEFI / src, "-o", obj])
        objs.append(obj)
    efi = out / "BOOTX64.EFI"
    run(["lld-link", "-subsystem:efi_application", "-entry:efi_main", "-nodefaultlib", "-brepro",
         "-filealign:512", "-out:" + str(efi)] + objs)
    return efi


SECTOR = 512
ESP_TYPE = uuid.UUID("C12A7328-F81F-11D2-BA4B-00A0C93EC93B")


def gpt_disk(path: pathlib.Path, total_mib: int):
    """Writes protective MBR + GPT (primary and backup) with one ESP from 1 MiB to the end."""
    total = total_mib * 1024 * 1024 // SECTOR
    first, last_usable = 2048, total - 34
    entries = bytearray(128 * 128)
    part_guid = uuid.UUID("45554B30-0000-4000-8000-000000000001")
    entries[0:128] = (ESP_TYPE.bytes_le + part_guid.bytes_le + struct.pack("<QQQ", first, last_usable, 0)
                      + "EFI System".encode("utf-16-le").ljust(72, b"\0"))
    ecrc = zlib.crc32(bytes(entries))

    def header(cur, other, entries_lba):
        h = bytearray(92)
        h[0:8] = b"EFI PART"
        struct.pack_into("<IIIIQQQQ", h, 8, 0x00010000, 92, 0, 0, cur, other, 34, last_usable)
        h[56:72] = uuid.UUID("45554B30-0000-4000-8000-0000000000FF").bytes_le
        struct.pack_into("<QIII", h, 72, entries_lba, 128, 128, ecrc)
        struct.pack_into("<I", h, 16, zlib.crc32(bytes(h)))
        return bytes(h).ljust(SECTOR, b"\0")

    mbr = bytearray(SECTOR)
    mbr[446 + 4] = 0xEE
    struct.pack_into("<II", mbr, 446 + 8, 1, min(total - 1, 0xFFFFFFFF))
    mbr[510:512] = b"\x55\xAA"
    with open(path, "wb") as f:
        f.truncate(total * SECTOR)
        f.seek(0); f.write(mbr)
        f.seek(SECTOR); f.write(header(1, total - 1, 2))
        f.seek(2 * SECTOR); f.write(entries)
        f.seek((total - 33) * SECTOR); f.write(entries)
        f.seek((total - 1) * SECTOR); f.write(header(total - 1, 1, total - 33))
    return first * SECTOR, (last_usable - first + 1)


def make_image(loader: pathlib.Path, kernel: pathlib.Path, out: pathlib.Path, total_mib=64,
               extra_files=None):
    """Builds out (a raw GPT disk image). extra_files: {esp_path: local_path} for tests only."""
    offset, sectors = gpt_disk(out, total_mib)
    target = f"{out}@@{offset}"
    run(["mformat", "-i", target, "-F", "-c", "1", "-T", sectors, "-v", "EUKESP", "::"])
    run(["mmd", "-i", target, "::/EFI", "::/EFI/BOOT", "::/EUK"])
    run(["mcopy", "-i", target, loader, "::/EFI/BOOT/BOOTX64.EFI"])
    if kernel is not None:
        run(["mcopy", "-i", target, kernel, "::/EUK/KERNEL.ELF"])
    for dst, src in (extra_files or {}).items():
        run(["mcopy", "-i", target, src, "::" + dst])
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--kernel", type=pathlib.Path, required=True, help="UEFI-capable euk.elf (build.py --uefi)")
    ap.add_argument("--out", type=pathlib.Path, required=True)
    ap.add_argument("--variant", choices=sorted(VARIANTS), default="release")
    ap.add_argument("--size-mib", type=int, default=64)
    a = ap.parse_args()
    efi = build_loader(a.out / "loader", a.variant)
    img = make_image(efi, a.kernel, a.out / "euk-uefi.img", a.size_mib)
    for p in (efi, a.kernel, img):
        print(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p}")
    print(f"UEFI image ready: {img}")


if __name__ == "__main__":
    main()
