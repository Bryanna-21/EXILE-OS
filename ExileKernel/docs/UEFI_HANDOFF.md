# UEFI Handoff Contract — Mission U1

## Register state at kernel entry

| Register | Value |
|---|---|
| `RDI` | Physical address of BootInfo v1 (8-byte aligned, < 1 GiB) |
| `RSI` | `0x424B5545` (BootInfo magic) |
| `RFLAGS` | IF=0, DF=0 |
| Mode | 64-bit long mode; firmware GDT/page tables still live |

The loader enters by `jmp` (no return). Entry address = `BootInfo.kernel_entry` = the PT_NOTE `uefi_entry`, **not** ELF `e_entry` (which stays the Multiboot `_start`).

## Adapter `euk_uefi_entry` (`.text.uefi`)

1. Verify `RSI == 0x424B5545`; else print `EUK FAIL: uefi handoff magic` (test-exit: write 0x11 to 0xF4) and halt.
2. Initialise COM1.
3. `lgdt` the EUK GDT and reload CS via `lretq`.
4. Switch to the kernel `stack_top`.
5. Rebuild the existing 1 GiB identity map (2 MiB pages, flags 0x83) and load it into CR3.
6. CR4 |= 0x620, clear PGE; CR0 clear EM/TS, set MP|WP; `fninit`; `ldmxcsr 0x1f80`.
7. Call `kernel_main_uefi(rdi)`.

This is the existing bootstrap map, not an incomplete replacement address space.

## Kernel side (`kernel_main_uefi`)

- `uefi_boot::read_handoff`: bounded physical read through the `PhysRead` trait (identity map, limit 1 GiB), decoding the header and the region array.
- `ValidatedBoot::validate` (existing boundary).
- `check_kernel`: loader-reported kernel bounds and entry must equal the running image.
- RSDP signature `RSD PTR ` checked when flagged.
- `init_physical_memory_intervals`: the shared reservation/allocator setup (the Multiboot path calls the same function), then `boot_tail`.

## BootInfo v1 usage

Magic 0x424B5545, version 1, header 88 bytes, region 24 bytes, max 256 regions, arch = x86_64. Flags: framebuffer (base, size) and ACPI RSDP only. See `BOOT_CONTRACT.md` for the authoritative ABI. C-built blobs are cross-validated by the Rust validators (22 cases, identical verdicts and error-variant names).

## Reservation ownership

The loader reports its kernel-image and handoff ranges as Reserved. The kernel additionally reserves its own image, BootInfo and region array explicitly. Reserved/allocated ranges are never offered as free memory (`reserve.rs`/`early_alloc.rs` invariants unchanged).

## Serial milestones (kernel)

`EUK: UEFI entry adapter reached` → `EUK: UEFI BootInfo v1 validated regions=N normalized=M usable-ranges=K` → kernel/entry line → framebuffer / RSDP lines → `EUK: UEFI physical memory reserved` → frame allocator ready → `EUK BOOT_OK`.


## Evidence scope

The original C/Rust cross-check and OVMF evidence were collected at U1 base commit `ebbda380`. The G3-rebased source includes additional bounds and overlap checks; rerun the pinned Rust tests and OVMF matrix on the integrated G3 branch before treating those historical results as current.
