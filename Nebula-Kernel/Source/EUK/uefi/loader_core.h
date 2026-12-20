/* EUK UEFI loader: firmware-independent logic (ELF validation, EFI memory-map conversion,
 * BootInfo v1 construction/validation, RSDP checks). SPDX-License-Identifier: Apache-2.0
 *
 * Nothing here calls firmware or touches hardware, so it is compiled both into the UEFI image
 * (freestanding) and into the host tests. All arithmetic on firmware- or file-supplied values is
 * checked; every function fails closed.
 *
 * BootInfo v1 is defined by Nebula-Kernel/Source/EUK/src/bootinfo.rs and docs/BOOT_CONTRACT.md. The constants
 * and layout below mirror it exactly and are cross-checked against the Rust validator by
 * scripts/test_u1.py; they must never be changed here alone.
 */
#ifndef EUK_LOADER_CORE_H
#define EUK_LOADER_CORE_H
#include <stddef.h>
#include <stdint.h>

/* ---- BootInfo v1 (bootinfo.rs) ------------------------------------------------------------ */
#define EUK_BOOTINFO_MAGIC 0x424B5545u
#define EUK_BOOTINFO_VERSION 1u
#define EUK_ARCH_X86_64 1u
#define EUK_ARCH_AARCH64 2u
#define EUK_FLAG_FRAMEBUFFER (1u << 0)
#define EUK_FLAG_ACPI_RSDP (1u << 1)
#define EUK_KNOWN_FLAGS (EUK_FLAG_FRAMEBUFFER | EUK_FLAG_ACPI_RSDP)
#define EUK_MAX_REGIONS 256u
#define EUK_BOOTINFO_SIZE 88u
#define EUK_REGION_SIZE 24u

/* memmap_norm.rs numeric kinds: 1 usable, 2 reserved, 3 ACPI reclaim, 4 ACPI NVS, 5 bad. */
#define EUK_KIND_USABLE 1u
#define EUK_KIND_RESERVED 2u
#define EUK_KIND_ACPI_RECLAIM 3u
#define EUK_KIND_ACPI_NVS 4u
#define EUK_KIND_BAD 5u

typedef struct {
    uint64_t start;
    uint64_t size;
    uint32_t kind;
    uint32_t pad;
} euk_region_t;

typedef struct {
    uint32_t magic;
    uint32_t version;
    uint32_t total_size;
    uint32_t arch;
    uint32_t flags;
    uint64_t memmap_paddr;
    uint64_t memmap_count;
    uint64_t kernel_phys_start;
    uint64_t kernel_phys_end;
    uint64_t kernel_entry;
    uint64_t framebuffer_paddr;
    uint64_t framebuffer_size;
    uint64_t rsdp_paddr;
} euk_bootinfo_t;

_Static_assert(sizeof(euk_region_t) == EUK_REGION_SIZE, "MemRegion is 24 bytes");
_Static_assert(sizeof(euk_bootinfo_t) == EUK_BOOTINFO_SIZE, "BootInfo is 88 bytes");
_Static_assert(_Alignof(euk_bootinfo_t) == 8, "BootInfo is 8-aligned");
_Static_assert(offsetof(euk_bootinfo_t, memmap_paddr) == 24, "memmap_paddr offset");
_Static_assert(offsetof(euk_bootinfo_t, rsdp_paddr) == 80, "rsdp_paddr offset");

/* Mirrors BootInfo::validate. Returns 0 when valid, otherwise a nonzero reason code. */
typedef enum {
    BI_OK = 0,
    BI_BAD_MAGIC,
    BI_BAD_VERSION,
    BI_BAD_ARCH,
    BI_UNKNOWN_FLAGS,
    BI_BAD_TOTAL_SIZE,
    BI_EMPTY_MEMMAP,
    BI_TOO_MANY_REGIONS,
    BI_NULL_MEMMAP,
    BI_MISALIGNED_MEMMAP,
    BI_RANGE_OVERFLOW,
    BI_KERNEL_MISALIGNED,
    BI_KERNEL_RANGE,
    BI_KERNEL_ENTRY,
    BI_FRAMEBUFFER,
    BI_RSDP
} bootinfo_status_t;
bootinfo_status_t bootinfo_validate(const euk_bootinfo_t *b);
const char *bootinfo_status_str(bootinfo_status_t s);

/* Mirrors bootinfo::validate_regions (non-empty, <= 256, no zero size, no start+size overflow). */
bootinfo_status_t regions_validate(const euk_region_t *r, uint64_t count);

typedef struct {
    uint64_t kernel_start, kernel_end, kernel_entry;
    uint64_t memmap_paddr, memmap_count;
    uint64_t framebuffer_paddr, framebuffer_size; /* size 0 = none */
    uint64_t rsdp_paddr;                          /* 0 = none */
} bootinfo_params_t;
/* Fills *out from verified loader facts. Does not validate; call bootinfo_validate afterwards. */
void bootinfo_build(euk_bootinfo_t *out, const bootinfo_params_t *p);

/* ---- ELF64 kernel image ------------------------------------------------------------------- */
#define KERNEL_MIN_PHYS 0x100000ull     /* below 1 MiB belongs to firmware and legacy */
#define KERNEL_MAX_PHYS 0x40000000ull   /* the kernel's bootstrap identity map (MAP_LIMIT) */
#define KERNEL_MAX_BYTES 0x4000000ull   /* 64 MiB resident image */
#define ELF_MAX_LOADS 16u
#define NT_EUK_UEFI_ENTRY 0x4B554501u   /* note name "EUK", desc {u32 abi=1, u32 0, u64 entry} */

typedef struct {
    uint64_t offset, filesz, paddr, memsz;
    uint32_t flags;
} elf_load_t;

typedef struct {
    uint32_t nloads;
    elf_load_t load[ELF_MAX_LOADS];
    uint64_t phys_lo;  /* page-aligned start of the image */
    uint64_t phys_hi;  /* page-aligned end (exclusive) */
    uint64_t uefi_entry;
} elf_image_t;

typedef enum {
    ELF_OK = 0,
    ELF_TOO_SMALL,
    ELF_BAD_MAGIC,
    ELF_BAD_CLASS,
    ELF_BAD_ENDIAN,
    ELF_BAD_VERSION,
    ELF_BAD_TYPE,
    ELF_BAD_MACHINE,
    ELF_BAD_PHENT,
    ELF_BAD_ALIGN,
    ELF_BAD_FLAGS,
    ELF_PH_RANGE,
    ELF_NO_LOAD,
    ELF_TOO_MANY_LOADS,
    ELF_SEG_FILE_RANGE,
    ELF_SEG_SIZE,
    ELF_SEG_OVERFLOW,
    ELF_SEG_BELOW_MIN,
    ELF_SEG_ABOVE_MAX,
    ELF_SEG_NOT_IDENTITY,
    ELF_SEG_OVERLAP,
    ELF_SEG_WX,
    ELF_DYNAMIC,
    ELF_IMAGE_TOO_LARGE,
    ELF_NO_UEFI_NOTE,
    ELF_BAD_NOTE,
    ELF_ENTRY_NOT_EXEC
} elf_status_t;
elf_status_t elf_parse(const uint8_t *file, uint64_t len, elf_image_t *out);
const char *elf_status_str(elf_status_t s);

/* ---- EFI memory map -> EUK regions -------------------------------------------------------- */
typedef struct {
    uint64_t start, end; /* [start, end), page aligned */
} phys_range_t;

typedef enum {
    CONV_OK = 0,
    CONV_BAD_ARGS,
    CONV_BAD_DESC_SIZE,
    CONV_BAD_MAP_SIZE,
    CONV_MISALIGNED,
    CONV_ZERO_PAGES,
    CONV_OVERFLOW,
    CONV_TOO_MANY
} conv_status_t;

/* Computes a page-rounded GetMemoryMap buffer size with 16 descriptor slots of slack. */
conv_status_t efi_map_buffer_capacity(uint64_t map_bytes, uint64_t desc_size, uint64_t *capacity);
uint32_t efi_type_to_kind(uint32_t efi_type);
/* Converts the firmware map. Usable-class memory that overlaps `reserved` (the loader's own
 * kernel image and handoff storage) is reported Reserved; adjacent equal kinds are merged. */
conv_status_t efi_map_convert(const uint8_t *map, uint64_t map_bytes, uint64_t desc_size,
                              const phys_range_t *reserved, uint32_t nreserved,
                              euk_region_t *out, uint32_t capacity, uint32_t *count);
const char *conv_status_str(conv_status_t s);

/* ---- ACPI RSDP ---------------------------------------------------------------------------- */
/* 1 when the structure at p (at least `avail` readable bytes) is a valid RSDP (checksums). */
int rsdp_valid(const uint8_t *p, uint64_t avail);

/* ---- freestanding helpers (also used by the host tests) ----------------------------------- */
int checked_add_u64(uint64_t a, uint64_t b, uint64_t *out);
int checked_mul_u64(uint64_t a, uint64_t b, uint64_t *out);
#endif
