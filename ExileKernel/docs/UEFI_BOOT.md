# EUK UEFI Boot Path — Mission U1

Status: U1 was exercised **on QEMU (TCG) with OVMF at its original base commit `ebbda380`**. The fixed overlay below is rebased for the G3 branch; its pinned kernel build and OVMF matrix must be rerun after integration. No physical-hardware claim. No Secure Boot support (no signature verification exists or is tested).

The UEFI path is additive. The Multiboot `_start`, the default build, GRUB support and the default boot path are unchanged in behaviour.

## Components

| Piece | Location | Notes |
|---|---|---|
| UEFI loader | `uefi/main.c`, `uefi/efi.h` | Freestanding C, PE32+ EFI application. Rust UEFI targets/Zig are unavailable; the kernel stays Rust. |
| Pure logic | `uefi/loader_core.{h,c}` | ELF64 validation, EFI-to-EUK memory conversion, BootInfo build/validate. Host-testable natively. |
| Kernel adapter | `src/arch/x86_64/entry.S` (`#ifdef EUK_UEFI`), `src/uefi_boot.rs`, `kernel_main_uefi` in `src/kernel.rs` | Reuses `boot_foundation::ValidatedBoot`, `memmap_norm`, and the existing allocator/reservations. |
| Linker script | `src/arch/x86_64/linker_uefi.ld` | Copy of `linker.ld` plus a PT_NOTE. |
| Image builder | `scripts/uefi_image.py` | Reproducible GPT + FAT32 ESP image. |
| Tests | `scripts/test_u1.py`, `scripts/uefi_test.py`, `uefi/tests/` | Host tests and 16-case OVMF matrix. |

## Loader toolchain

`clang -target x86_64-unknown-windows -ffreestanding -fshort-wchar -mno-red-zone -fno-stack-protector -fno-pic -O2 -std=c11 -Wall -Wextra -Werror`, linked by `lld-link -subsystem:efi_application -entry:efi_main -nodefaultlib -brepro -filealign:512`.

## Boot sequence (`efi_main`)

1. Serial init (COM1, port I/O), banner `EUK-UEFI: EXILE UEFI loader start`.
2. Read `\EUK\KERNEL.ELF` from the loaded image's volume.
3. `elf_parse`: validate ELF64 (see below). Any failure is reported and the loader returns an error status (test-exit builds also write 0x11 to port 0xF4).
4. Allocate and load PT_LOAD segments at their exact link addresses (`AllocateAddress`, `EfiLoaderCode`); zero BSS; re-verify the loaded bytes.
5. Locate the GOP framebuffer (optional) and the ACPI RSDP (ACPI 2.0 GUID, then 1.0; signature and checksum verified).
6. Allocate handoff storage: 3 pages `AllocateMaxAddress` below 1 GiB, `EfiLoaderData` (BootInfo at page 0, region array at +0x1000).
7. Memory-map loop: size probe, pool buffer (+16 descriptors slack), `GetMemoryMap`, convert, build and validate BootInfo, `ExitBootServices(key)`.
8. After success: no firmware call, no allocation, `cli`, serial via port I/O only, then `jmp` to the UEFI entry.

Every allocation is tracked and released on any failure path before returning to the firmware.

## ELF validation policy

Accepted: ELF64, little-endian, `ET_EXEC`, `EM_X86_64`, program headers in bounds, at least one PT_LOAD, `p_filesz <= p_memsz`, segments inside the file, no overlap, no W+X segment, no PT_INTERP/PT_DYNAMIC, kernel physical range within [1 MiB, 1 GiB) and at most 64 MiB, and a PT_NOTE named `EUK`, type `0x4B554501`, `desc = {u32 abi=1, u32 0, u64 uefi_entry}` with the entry inside an executable PT_LOAD. A Multiboot-only ELF (no note) is refused. All arithmetic is overflow-checked.

## Memory-type conversion

Numbering is the `memmap_norm.rs` one. LoaderCode/Data, BootServicesCode/Data and Conventional become 1 (usable). RuntimeServices, MMIO, port space, PAL, persistent, unaccepted, reserved and every OS/OEM/unknown type become 2 (reserved). ACPI reclaim 3, ACPI NVS 4, unusable 5. The loader's own kernel-image and handoff ranges are carved out of usable memory and reported Reserved (the kernel also reserves them: defense in depth). Adjacent equal kinds are merged; more than 256 regions is a failure.

## ExitBootServices

A stale key (`EFI_INVALID_PARAMETER`) triggers a fresh `GetMemoryMap` and retry, up to 8 attempts. All conversion happens before the call, so failure can still return to the firmware. After success `g_after_ebs=1` and the Boot Services pointer is cleared.

## Building and running

```text
python3 scripts/build.py --output out --test-exit --uefi
python3 scripts/uefi_image.py --kernel out/euk.elf --out euk-uefi.img   # see --help for variants
EUK_OVMF_CODE=/path/OVMF_CODE.fd EUK_OVMF_VARS=/path/OVMF_VARS.fd python3 scripts/uefi_test.py --logs logs
python3 scripts/test_u1.py       # host tests
```

`uefi_test.py` skips with a notice if OVMF is absent unless `EUK_REQUIRE_OVMF=1`. The expected exit code is 33 (kernel BOOT_OK, `--test-exit`) for success and 35 for every failure case.

## Known limitations

- QEMU TCG + OVMF evidence only; physical hardware untested.
- No Secure Boot; no signature verification.
- BootInfo v1 has no pixel-format/stride field: only framebuffer base and size are passed.
- `--uefi` is restricted to the non-SMP boot profile; it cannot be combined with `--smp`, `--demo`, `--traps`, `--irq`, `--vm-selftest`, or Multiboot-only `--fault` injections.
- The kernel needs 0x100000 and its link range free at load; otherwise the loader fails explicitly.
- Firmware page tables are replaced by the same 1 GiB bootstrap identity map used by the Multiboot path (not a new address space; no CR3/page-table ownership change).
- Loader and boot-services memory is reported usable after ExitBootServices.
- The refactored default (Multiboot) image is not byte-identical to the pre-U1 image (a `boot_tail`/`init_physical_memory_intervals` extraction moved code); its serial output was verified identical.
