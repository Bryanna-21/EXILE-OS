# Nebula native boot userland

This directory contains the first native x86-64 userland payload used by the MVP boot image.

- `init.S` is the ring-3 interactive serial shell and runs directly as native PID 1. It provides `help`, `version`, `clear`, `ls [PATH]`, `cat PATH`, and `save TEXT`. `ls` and `cat` read the ATA-backed FAT32 disk; `save` replaces the pre-seeded `/var/NEBULA.TXT` file through a bounded multi-cluster FAT32 write syscall (up to 4 KiB).
- PID 1 and the shell remain one process for this first bootable slice. Splitting them into separate processes is gated on the canonical child-process spawn/wait regression path becoming QEMU-green; the existing failure is not hidden by this MVP.
- `userland.ld` separates executable/read-only and writable ELF load segments (W^X).
- `build.sh` builds the static ELF64 PID 1 module using the CI-provided GNU toolchain.
- `grub-mvp.cfg` loads the native kernel and PID 1 as Multiboot modules.
- `test_mvp.py` boots the assembled ISO under QEMU, exercises directory listing and file reads, writes `/var/NEBULA.TXT`, then cold-boots a second QEMU instance against the same disk and verifies the contents survived.

## Initial syscall ABI

The canonical Nebula runtime variant exposes these bounded COM1 console calls:

| Number | Name | Contract |
| --- | --- | --- |
| `0x200` | console write | `rdi` user buffer, `rsi` byte count (0–256); returns bytes written or a negative error |
| `0x201` | console read | `rdi` writable user buffer, `rsi` capacity (0–256); non-blocking, returns bytes read or `-11` when no input is ready |
| `0x1FF` | rootfs write | `rdi` path pointer, `rsi` path length (1–128), `rdx` data pointer, `r10` data length (1–512); replaces an existing 8.3 file (up to 4 KiB) |

The kernel validates the complete user buffer through its registered address-space mapping before copying. Reads are non-blocking so a user process can yield instead of pinning the CPU while waiting for serial input.

## Current limits

This is a first bootable userland slice, not a complete installable OS. The MVP ISO still does not embed the disk-backed root filesystem. The current writable path is deliberately narrow: it replaces an existing 8.3 file with at most 4 KiB of data across bounded FAT32 clusters. It does not support general file creation, deletion, rename, journaling, or crash recovery. The kernel does not yet mount the root filesystem through the VFS, and there is no device-backed terminal service or installer. The console ABI is an early x86-64 serial bring-up interface; it is not the final terminal/device ABI.
