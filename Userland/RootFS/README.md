# Nebula disk root filesystem

This directory defines the first reproducible disk-backed root filesystem image.

- build.sh creates a 128 MiB raw disk image with an MBR partition table and a FAT32 partition beginning at LBA 2048.
- The image is seeded with the initial /etc, /bin, /sbin, and /var hierarchy. `/etc/services/omni-service.conf` selects the boot-provided module used by the first native service-supervision fixture.
- The FAT32 volume is writable at the image-format level and can be inspected with mtools.
- `/var/NEBULA.TXT` is seeded as an empty 8.3 test file for the bounded native write path.
- CI will validate the partition table, filesystem, expected files, and SHA-256 digest.

## Integration boundary

This is a real disk image artifact, not yet a mounted root filesystem. The early Nebula ATA PIO path can now update an existing 8.3 file using a bounded multi-cluster FAT32 write and flush (up to 4 KiB); the native `save TEXT` shell command writes `/var/NEBULA.TXT`. The QEMU test boots twice against the same disk and verifies the data survives the cold restart. The native syscalls now enter through a kernel-owned root VFS mount boundary. PID 1 reads the service module identifier from `/etc/services/omni-service.conf` through the mounted-root read syscall before requesting supervision. The kernel still currently permits only the initial `omni-service` policy entry; multiple configurable services, persistent manifests, dependencies, and user-space service-directory IPC are not yet implemented. The current VFS adapter validates and mounts the FAT32 volume, then routes bounded read, directory enumeration, and existing-file replacement operations to the ATA/FAT32 backend. This is an initial mounted-root integration, not yet a general VFS with file descriptors, caching, permissions, create/delete/rename, journaling, or crash recovery. The Storage Manager remains a separate read-only hosted implementation. The manifest therefore keeps `kernel_mount_integration` and `installable_os` false.
