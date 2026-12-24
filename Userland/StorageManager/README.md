# EXILE-OS Storage Manager (ESM)

Portable C++17 storage-coordination core. It registers block devices, validates block I/O, discovers MBR/GPT partitions, probes explicitly registered filesystem drivers, and coordinates mount/unmount through the VFS adapter.

## Filesystem support

- **FAT32:** read-only driver with boot-sector and volume geometry validation, FAT chain traversal, directory enumeration, 8.3 names, validated VFAT long names, and file reads across fragmented clusters.
- FAT32 write, create, remove, rename, truncate, and repair operations are deliberately unsupported.

## User-space storage service core

`storage_service.hpp` exposes a transport-neutral control plane for device enumeration and inspection, partition discovery, verified partition mounting, unmounting, and safe device removal. Mount requests select a freshly discovered partition by index; the service never accepts caller-supplied partition geometry. Mount paths are bounded and reject traversal, empty components, embedded NULs, and the filesystem root.

This is the service-side core, not a running daemon or a kernel IPC bridge. It is deliberately transport-neutral because the production kernel-to-userland block-device channel and syscall dispatch are not yet wired. A future IPC endpoint can map authenticated, bounded messages onto this API without changing storage ownership or trusting client-supplied device objects.

## POSIX block-device adapter

`posix_block_device.hpp` adds a bounded POSIX `pread`/`pwrite` adapter for regular disk-image files and block-device nodes. It validates supplied geometry, rejects non-regular/non-block paths, checks regular-image capacity, handles interrupted/short I/O, enforces read-only mode, and avoids following a final-component symlink when `O_NOFOLLOW` is available. Device identity and block geometry are deliberately supplied by a trusted discovery layer; the adapter does not infer them from arbitrary paths. This is an I/O backend and integration seam, not a running storage daemon or a kernel transport. `storage_device_bridge.hpp` now connects a trusted discovery provider's stable identity, path, and geometry records to this backend and the ESM registry. It rejects duplicate identities/paths, refuses silent identity rebinding when geometry changes, treats failed enumeration as distinct from an empty bus, and removes disappeared devices through the Storage Manager so mounted devices remain protected. The provider is deliberately injected: this bridge does not scan sysfs, probe PCI, or invent a kernel-to-userland device ABI.

## Validation boundary

ESM and the C++ VFS are currently host-testable components. Their tests exercise in-memory block devices and a file-backed FAT32 disk-image fixture, including partition discovery, mount, VFS lookup/read/enumeration, read-only behavior, unmount, and device removal.

This does **not** establish a production kernel storage path or QEMU guest disk mount. The EUK Rust block module currently defines a checked block-I/O contract but no production controller driver; the EUK Rust VFS currently provides bounded metadata/path operations, not a disk-backed filesystem. No controller, kernel-to-userland block-device ABI, storage-service ABI, or syscall bridge is claimed here. Physical hardware and target-kernel validation remain separate work.

## Build and test

```sh
cmake -S . -B build-debug -DCMAKE_BUILD_TYPE=Debug
cmake --build build-debug --parallel
ctest --test-dir build-debug --output-on-failure
cmake -S . -B build-release -DCMAKE_BUILD_TYPE=Release
cmake --build build-release --parallel
ctest --test-dir build-release --output-on-failure
```

Sanitizers: configure with `-DCMAKE_CXX_FLAGS='-fsanitize=address,undefined -fno-omit-frame-pointer'` and `-DCMAKE_EXE_LINKER_FLAGS='-fsanitize=address,undefined'`.

## Layout

- `include/exile/storage/storage_manager.hpp`: public storage and filesystem-driver interfaces.
- `include/exile/storage/fat32.hpp`: read-only FAT32 driver interface.
- `include/exile/storage/posix_block_device.hpp`: bounded POSIX block-device I/O adapter.
- `include/exile/storage/storage_device_bridge.hpp`: trusted-discovery-to-backend registration bridge.
- `include/exile/storage/vfs_mount_adapter.hpp`: ESM-to-C++-VFS mount adapter.
- `src/storage_manager.cpp`: device registry, checked I/O, MBR/GPT parser, driver registry, and mount orchestration.
- `src/fat32.cpp`: FAT32 volume validation, cluster traversal, namespace, and read path.
- `src/posix_block_device.cpp`: checked file/block-device node I/O.
- `src/storage_device_bridge.cpp`: discovery snapshot validation, backend creation, registration, and safe removal.
- `src/vfs_mount_adapter.cpp`: concrete C++ VFS registration and lifecycle adapter.
- `tests/esm_tests.cpp`, `tests/esm_vfs_adapter_tests.cpp`, `tests/fat32_tests.cpp`, `tests/storage_service_tests.cpp`, `tests/posix_block_device_tests.cpp`, and `tests/storage_device_bridge_tests.cpp`: host regression suites.
