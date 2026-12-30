# Nebula native boot userland

This directory contains the first native x86-64 userland payload used by the MVP boot image.

- `init.S` is the ring-3 interactive serial shell and runs directly as native PID 1. It provides `help`, `version`, `clear`, and `cat PATH`; `cat` reads bounded paths through the kernel's read-only FAT32 rootfs syscall.
- PID 1 and the shell remain one process for this first bootable slice. Splitting them into separate processes is gated on the canonical child-process spawn/wait regression path becoming QEMU-green; the existing failure is not hidden by this MVP.
- `userland.ld` separates executable/read-only and writable ELF load segments (W^X).
- `build.sh` builds the static ELF64 PID 1 module using the CI-provided GNU toolchain.
- `grub-mvp.cfg` loads the native kernel and PID 1 as Multiboot modules.
- `test_mvp.py` boots the assembled ISO under QEMU and checks the shell prompt, help response, and reads `/etc/fstab` and `/etc/motd` from the FAT32 rootfs.

## Initial syscall ABI

The canonical Nebula runtime variant exposes these bounded COM1 console calls:

| Number | Name | Contract |
| --- | --- | --- |
| `0x200` | console write | `rdi` user buffer, `rsi` byte count (0–256); returns bytes written or a negative error |
| `0x201` | console read | `rdi` writable user buffer, `rsi` capacity (0–256); non-blocking, returns bytes read or `-11` when no input is ready |

The kernel validates the complete user buffer through its registered address-space mapping before copying. Reads are non-blocking so a user process can yield instead of pinning the CPU while waiting for serial input.

## Current limits

This is a first bootable userland slice, not a complete installable OS. The MVP image does not yet contain a disk-backed root filesystem, writable FAT32, a device-backed terminal service, or an installer. The console ABI is an early x86-64 serial bring-up interface; it is not the final terminal/device ABI.
