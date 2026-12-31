# Nebula disk root filesystem

This directory defines the first reproducible disk-backed root filesystem image.

- build.sh creates a 128 MiB raw disk image with an MBR partition table and a FAT32 partition beginning at LBA 2048.
- The image is seeded with the initial /etc, /bin, /sbin, and /var hierarchy.
- The FAT32 volume is writable at the image-format level and can be inspected with mtools.
- `/var/NEBULA.TXT` is seeded as an empty 8.3 test file for the bounded native write path.
- CI will validate the partition table, filesystem, expected files, and SHA-256 digest.

## Integration boundary

This is a real disk image artifact, not yet a mounted root filesystem. The early Nebula ATA PIO path can now update an existing 8.3 file using a bounded multi-cluster FAT32 write and flush (up to 4 KiB); the native `save TEXT` shell command writes `/var/NEBULA.TXT`. The QEMU test boots twice against the same disk and verifies the data survives the cold restart. This is not yet a general create/delete/rename API, unbounded/general-purpose file writes, a mounted VFS, journaling, or crash recovery. The Storage Manager remains a separate read-only hosted implementation. The manifest therefore keeps `kernel_mount_integration` and `installable_os` false.
