# Nebula native boot userland

This directory contains the first native x86-64 userland payload used by the MVP boot image.

- `init.S` is the ring-3 interactive serial shell and runs directly as native PID 1. It provides `help`, `version`, `clear`, `ls [PATH]`, `cat PATH`, and `save TEXT`, and `run MODULE` to launch a named bootloader-provided ELF child, plus `exec PATH` to load a static ELF64 executable from the mounted FAT32 root and wait for its exit status, and `service` to read `/etc/services/omni-service.conf` from the mounted root filesystem and supervise the selected boot-provided service fixture. `ls` and `cat` read the ATA-backed FAT32 disk; `save` replaces the pre-seeded `/var/NEBULA.TXT` file through a bounded multi-cluster FAT32 write syscall (up to 4 KiB).
- PID 1 remains the interactive shell, but the bootable image now exercises native child creation and wait using a separately loaded ELF module. The filesystem loader accepts bounded static ET_EXEC x86-64 files up to 4 KiB. Its initial stack now carries conventional `argc`, `argv`, `envp`, and `AT_NULL` data; the MVP shell tokenizes arguments on spaces (quotes and escaping are not implemented) and currently supplies `NEBULA_OS=EXILE` as its environment.
- `userland.ld` separates executable/read-only and writable ELF load segments (W^X).
- `build.sh` builds the static ELF64 PID 1 shell and the native `nebula-demo` child fixture using the CI-provided GNU toolchain. The rootfs builder also installs a copy at `/bin/DEMO.ELF` for the VFS execution test.
- `grub-mvp.cfg` loads the native kernel, PID 1, and the named `nebula-demo` child ELF as Multiboot modules.
- `test_mvp.py` boots the assembled ISO under QEMU, exercises directory listing and file reads, spawns and waits for `nebula-demo` both as a boot module and from `/bin/DEMO.ELF` on FAT32, writes `/var/NEBULA.TXT`, then cold-boots a second QEMU instance against the same disk and verifies the contents survived.

## Initial syscall ABI

The canonical Nebula runtime variant exposes these bounded COM1 console calls:

| Number | Name | Contract |
| --- | --- | --- |
| `0x200` | console write | `rdi` user buffer, `rsi` byte count (0–256); returns bytes written or a negative error |
| `0x201` | console read | `rdi` writable user buffer, `rsi` capacity (0–256); non-blocking, returns bytes read or `-11` when no input is ready |
| `0x1FF` | rootfs write | `rdi` path pointer, `rsi` path length (1–128), `rdx` data pointer, `r10` data length (1–4096); replaces an existing 8.3 file |
| `0x1F8` | filesystem process exec | `rdi` path, `rsi` path length, `rdx` NUL-separated extra-argument block, `r10` block length, `r8` NUL-separated `KEY=VALUE` environment block, `r9` block length; `argv[0]` is the executable path |

The kernel validates the complete user buffer through its registered address-space mapping before copying. Reads are non-blocking so a user process can yield instead of pinning the CPU while waiting for serial input.

The `service` command runs the existing B11 supervisor policy through the real process loader, scheduler, heartbeat syscall, exit reconciliation and resource reaper; QEMU verifies one initial launch, two bounded restarts and restart-budget exhaustion. The process-entry stack is bounded to 16 arguments and 16 environment entries, 128 bytes per string, and 1 KiB total string data. Packed syscall vectors must be NUL-terminated; malformed, empty, oversized, or invalid environment entries are rejected before the child is published.

## Current limits

This is a first bootable userland slice, not a complete installable OS. The MVP ISO still does not embed the disk-backed root filesystem. The current writable path is deliberately narrow: it replaces an existing 8.3 file with at most 4 KiB of data across bounded FAT32 clusters. It does not support general file creation, deletion, rename, journaling, or crash recovery. The FAT32 root is mounted through the kernel VFS boundary, but there is no journaling or crash recovery, device-backed terminal service, or installer. The console ABI is an early x86-64 serial bring-up interface; it is not the final terminal/device ABI.
