# EXILE-OS Storage Manager (ESM)

Portable C++17 storage-coordination core. It registers block devices, validates block I/O, discovers MBR/GPT partitions, probes explicitly registered filesystem drivers, and coordinates mount/unmount through a narrow VFS adapter.

This is a host-testable component, not a production hardware service. The only block device used by tests is an in-memory fixture. No FAT/ext4/NTFS driver, physical controller, ESS service ABI, syscall ABI, or kernel bridge is included.

## Build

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

- `include/exile/storage/storage_manager.hpp`: public interfaces.
- `src/storage_manager.cpp`: registry, I/O validation, MBR/GPT parser, driver registry, VFS orchestration.
- `tests/esm_tests.cpp`: host fixtures and regression groups.
