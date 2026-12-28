# Nebula disk root filesystem

This directory defines the first reproducible disk-backed root filesystem image.

- build.sh creates a 128 MiB raw disk image with an MBR partition table and a FAT32 partition beginning at LBA 2048.
- The image is seeded with the initial /etc, /bin, /sbin, and /var hierarchy.
- The FAT32 volume is writable at the image-format level and can be inspected with mtools.
- CI will validate the partition table, filesystem, expected files, and SHA-256 digest.

## Integration boundary

This is a real disk image artifact, not yet a mounted root filesystem. The current Nebula kernel has no production block-controller driver or kernel-to-userland block-device transport, and the current FAT32 Storage Manager driver is read-only. The manifest therefore keeps kernel_mount_integration and installable_os false. The next integration step is a kernel-owned block-device path and a QEMU guest test that mounts this partition as /.
