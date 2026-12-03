/* Host tests for uefi/loader_core.c (native clang, ASan+UBSan). SPDX-License-Identifier: Apache-2.0
 *   loader_core_test [--blobs DIR] [--elf KERNEL.ELF]
 * --blobs writes C-built BootInfo objects plus a manifest for the Rust cross-check
 *         (scripts/test_u1.py feeds them to the real bootinfo.rs / boot_foundation.rs validators).
 * --elf   additionally validates a real UEFI-capable kernel image and prints the result. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "../loader_core.h"

static int g_fail, g_pass;
#define CHECK(c)                                                         \
    do {                                                                 \
        if (c) g_pass++;                                                 \
        else { g_fail++; printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #c); } \
    } while (0)

static void w16(uint8_t *p, uint16_t v) { memcpy(p, &v, 2); }
static void w32(uint8_t *p, uint32_t v) { memcpy(p, &v, 4); }
static void w64(uint8_t *p, uint64_t v) { memcpy(p, &v, 8); }

/* ---- synthetic ELF -------------------------------------------------------------------------- */
#define FILE_LEN 0x4000
#define PH0 64
static uint8_t elf[FILE_LEN];
static void ph(int i, uint32_t type, uint32_t flags, uint64_t off, uint64_t v, uint64_t pa,
               uint64_t fsz, uint64_t msz) {
    uint8_t *p = elf + PH0 + i * 56;
    w32(p, type); w32(p + 4, flags); w64(p + 8, off); w64(p + 16, v); w64(p + 24, pa);
    w64(p + 32, fsz); w64(p + 40, msz); w64(p + 48, 0x1000);
}
static void note(uint8_t *p, uint32_t type, uint32_t descsz, uint32_t abi, uint64_t entry) {
    w32(p, 4); w32(p + 4, descsz); w32(p + 8, type);
    memcpy(p + 12, "EUK", 4);
    w32(p + 16, abi); w32(p + 20, 0); w64(p + 24, entry);
}
/* text RX @1M, rodata R @1M+0x2000, data RW @1M+0x3000 (bss), note inside rodata file range. */
static void good_elf(void) {
    memset(elf, 0, sizeof elf);
    memcpy(elf, "\x7f" "ELF", 4);
    elf[4] = 2; elf[5] = 1; elf[6] = 1;
    w16(elf + 16, 2); w16(elf + 18, 62); w32(elf + 20, 1);
    w64(elf + 24, 0x100000); w64(elf + 32, PH0);
    w16(elf + 52, 64); w16(elf + 54, 56); w16(elf + 56, 4);
    ph(0, 1, 5, 0x1000, 0x100000, 0x100000, 0x800, 0x800);
    ph(1, 1, 4, 0x2000, 0x102000, 0x102000, 0x100, 0x100);
    ph(2, 1, 6, 0x3000, 0x103000, 0x103000, 0x100, 0x2000);
    ph(3, 4, 4, 0x2000, 0x102000, 0x102000, 0x20, 0x20);
    note(elf + 0x2000, NT_EUK_UEFI_ENTRY, 16, 1, 0x100040);
}
static elf_status_t parse(elf_image_t *o) { return elf_parse(elf, FILE_LEN, o); }

static void test_elf(void) {
    elf_image_t im;
    int i;
    good_elf();
    CHECK(parse(&im) == ELF_OK);
    CHECK(im.nloads == 3 && im.phys_lo == 0x100000 && im.phys_hi == 0x105000);
    CHECK(im.uefi_entry == 0x100040);

    CHECK(elf_parse(elf, 10, &im) == ELF_TOO_SMALL);
    CHECK(elf_parse(elf, 0, &im) == ELF_TOO_SMALL);
    good_elf(); w16(elf + 52, 63); CHECK(parse(&im) == ELF_BAD_PHENT);
    good_elf(); w64(elf + PH0 + 48, 3); CHECK(parse(&im) == ELF_BAD_ALIGN);
    good_elf(); w64(elf + PH0 + 48, 0x2000); CHECK(parse(&im) == ELF_BAD_ALIGN);
    good_elf(); w32(elf + PH0 + 4, 0x85); CHECK(parse(&im) == ELF_BAD_FLAGS);
    good_elf(); w64(elf + PH0 + 40, 0); CHECK(parse(&im) == ELF_SEG_SIZE);
    struct { const char *name; int off; uint8_t val; elf_status_t want; } b[] = {
        {"magic", 0, 0x7e, ELF_BAD_MAGIC}, {"class32", 4, 1, ELF_BAD_CLASS},
        {"big-endian", 5, 2, ELF_BAD_ENDIAN}, {"ident version", 6, 2, ELF_BAD_VERSION},
        {"ET_DYN", 16, 3, ELF_BAD_TYPE}, {"ET_REL", 16, 1, ELF_BAD_TYPE},
        {"i386", 18, 3, ELF_BAD_MACHINE}, {"aarch64", 18, 183, ELF_BAD_MACHINE},
        {"e_version", 20, 2, ELF_BAD_VERSION}, {"phentsize", 54, 32, ELF_BAD_PHENT},
        {"phnum 0", 56, 0, ELF_NO_LOAD},
    };
    for (i = 0; i < (int)(sizeof b / sizeof b[0]); i++) {
        elf_status_t s;
        good_elf();
        elf[b[i].off] = b[i].val;
        s = parse(&im);
        if (s != b[i].want) printf("  case '%s': got %d want %d\n", b[i].name, s, b[i].want);
        CHECK(s == b[i].want);
    }
    good_elf(); w64(elf + 32, FILE_LEN - 8); CHECK(parse(&im) == ELF_PH_RANGE);
    good_elf(); w64(elf + 32, UINT64_MAX - 10); CHECK(parse(&im) == ELF_PH_RANGE);
    good_elf(); w16(elf + 56, 0xFFFF); CHECK(parse(&im) == ELF_PH_RANGE);
    /* segment faults */
    good_elf(); ph(0, 1, 5, 0x1000, 0x100000, 0x100000, 0x900, 0x800); CHECK(parse(&im) == ELF_SEG_SIZE);
    good_elf(); ph(0, 1, 5, FILE_LEN, 0x100000, 0x100000, 0x10, 0x10); CHECK(parse(&im) == ELF_SEG_FILE_RANGE);
    good_elf(); ph(0, 1, 5, UINT64_MAX - 4, 0x100000, 0x100000, 0x10, 0x10); w64(elf + PH0 + 48, 1); CHECK(parse(&im) == ELF_SEG_FILE_RANGE);
    good_elf(); ph(0, 1, 5, 0x1000, UINT64_MAX - 7, UINT64_MAX - 7, 0x10, 0x20); w64(elf + PH0 + 48, 1); CHECK(parse(&im) == ELF_SEG_OVERFLOW);
    good_elf(); ph(0, 1, 5, 0x1000, 0x200000, 0x100000, 0x10, 0x10); CHECK(parse(&im) == ELF_SEG_NOT_IDENTITY);
    good_elf(); ph(0, 1, 5, 0x1000, 0x80000, 0x80000, 0x10, 0x10); CHECK(parse(&im) == ELF_SEG_BELOW_MIN);
    good_elf(); ph(0, 1, 5, 0x1000, 0, 0, 0x10, 0x10); CHECK(parse(&im) == ELF_SEG_BELOW_MIN);
    good_elf(); ph(0, 1, 5, 0x1000, 0x3FFFF000, 0x3FFFF000, 0x10, 0x2000); CHECK(parse(&im) == ELF_SEG_ABOVE_MAX);
    good_elf(); ph(0, 1, 7, 0x1000, 0x100000, 0x100000, 0x10, 0x10); CHECK(parse(&im) == ELF_SEG_WX);
    good_elf(); ph(1, 1, 4, 0x2000, 0x100400, 0x100400, 0x10, 0x10); w64(elf + PH0 + 56 + 48, 1); CHECK(parse(&im) == ELF_SEG_OVERLAP);
    good_elf(); ph(2, 1, 6, 0x3000, 0x103000, 0x103000, 0x100, 0x4000010); CHECK(parse(&im) == ELF_IMAGE_TOO_LARGE);
    good_elf(); ph(0, 3, 4, 0, 0, 0, 0, 0); CHECK(parse(&im) == ELF_DYNAMIC);
    good_elf(); ph(0, 2, 4, 0, 0, 0, 0, 0); CHECK(parse(&im) == ELF_DYNAMIC);
    good_elf(); ph(0, 6, 4, 0, 0, 0, 0, 0); ph(1, 6, 4, 0, 0, 0, 0, 0); ph(2, 6, 4, 0, 0, 0, 0, 0);
    CHECK(parse(&im) == ELF_NO_LOAD);
    /* zero-size loads are ignored, not accepted as the image */
    good_elf(); w16(elf + 56, 5); ph(4, 1, 5, 0, 0x100000, 0x100000, 0, 0); CHECK(parse(&im) == ELF_OK && im.nloads == 3);
    /* too many loads */
    {
        int k;
        good_elf();
        w16(elf + 56, 17);
        for (k = 0; k < 17; k++) ph(k, 1, 4, 0x2000, 0x100000 + k * 0x1000, 0x100000 + k * 0x1000, 0x10, 0x10);
        CHECK(parse(&im) == ELF_TOO_MANY_LOADS);
    }
    /* note faults */
    good_elf(); ph(3, 6, 4, 0, 0, 0, 0, 0); CHECK(parse(&im) == ELF_NO_UEFI_NOTE);
    good_elf(); w16(elf + 56, 3); CHECK(parse(&im) == ELF_NO_UEFI_NOTE);
    good_elf(); note(elf + 0x2000, NT_EUK_UEFI_ENTRY, 8, 1, 0x100040); CHECK(parse(&im) == ELF_BAD_NOTE);
    good_elf(); note(elf + 0x2000, NT_EUK_UEFI_ENTRY, 16, 2, 0x100040); CHECK(parse(&im) == ELF_BAD_NOTE);
    good_elf(); w32(elf + 0x2000 + 20, 1); CHECK(parse(&im) == ELF_BAD_NOTE);
    good_elf(); ph(3, 4, 4, 0x2000, 0, 0, 0x14, 0x14); CHECK(parse(&im) == ELF_BAD_NOTE);
    good_elf(); w32(elf + 0x2000, 0xFFFFFFF0u); CHECK(parse(&im) == ELF_NO_UEFI_NOTE || parse(&im) == ELF_BAD_NOTE);
    good_elf(); ph(3, 4, 4, FILE_LEN - 4, 0, 0, 0x20, 0x20); CHECK(parse(&im) == ELF_BAD_NOTE);
    good_elf(); note(elf + 0x2000, 0x1234, 16, 1, 0x100040); CHECK(parse(&im) == ELF_NO_UEFI_NOTE);
    good_elf(); note(elf + 0x2000, NT_EUK_UEFI_ENTRY, 16, 1, 0x102010); CHECK(parse(&im) == ELF_ENTRY_NOT_EXEC);
    good_elf(); note(elf + 0x2000, NT_EUK_UEFI_ENTRY, 16, 1, 0x100800); CHECK(parse(&im) == ELF_ENTRY_NOT_EXEC);
    good_elf(); note(elf + 0x2000, NT_EUK_UEFI_ENTRY, 16, 1, 0); CHECK(parse(&im) == ELF_ENTRY_NOT_EXEC);
    /* wrong note owner name */
    good_elf(); elf[0x2000 + 12] = 'X'; CHECK(parse(&im) == ELF_NO_UEFI_NOTE);
    /* Every strict prefix of a valid file is rejected, never read out of bounds (ASan). */
    good_elf();
    for (i = 0; i < FILE_LEN; i += 7) {
        elf_status_t s = elf_parse(elf, (uint64_t)i, &im);
        if (i < 0x2020 || i < 0x1000 + 0x800) CHECK(s != ELF_OK);
    }
    CHECK(elf_status_str(ELF_OK) != NULL && elf_status_str(ELF_ENTRY_NOT_EXEC) != NULL);
}

/* ---- memory map ----------------------------------------------------------------------------- */
static uint8_t mapbuf[48 * 300];
static void desc(int i, uint32_t stride, uint32_t type, uint64_t start, uint64_t pages) {
    uint8_t *p = mapbuf + (size_t)i * stride;
    memset(p, 0, stride);
    w32(p, type); w64(p + 8, start); w64(p + 24, pages); w64(p + 32, 0xF);
}

static void test_convert(void) {
    euk_region_t out[300];
    uint32_t n;
    phys_range_t res[2] = {{0x100000, 0x126000}, {0x2000000, 0x2003000}};
    uint32_t t;
    int i;
    /* map-buffer sizing uses checked arithmetic and page rounding. */
    {
        uint64_t cap = 0;
        CHECK(efi_map_buffer_capacity(6144, 48, &cap) == CONV_OK && cap == 8192);
        CHECK(efi_map_buffer_capacity(0, 48, &cap) == CONV_BAD_MAP_SIZE);
        CHECK(efi_map_buffer_capacity(6144, 8, &cap) == CONV_BAD_DESC_SIZE);
        CHECK(efi_map_buffer_capacity(UINT64_MAX, 4096, &cap) == CONV_OVERFLOW);
        CHECK(efi_map_buffer_capacity(6144, 48, NULL) == CONV_BAD_ARGS);
    }
    /* type table */
    {
        static const uint32_t want[16] = {2, 1, 1, 1, 1, 2, 2, 1, 5, 3, 4, 2, 2, 2, 2, 2};
        for (t = 0; t < 16; t++) CHECK(efi_type_to_kind(t) == want[t]);
        CHECK(efi_type_to_kind(16) == 2 && efi_type_to_kind(0x80000000u) == 2 &&
              efi_type_to_kind(0x7FFFFFFFu) == 2 && efi_type_to_kind(0xFFFFFFFFu) == 2);
    }
    /* basic + merge + stride 48 */
    desc(0, 48, 7, 0, 160);          /* conventional 0..640K */
    desc(1, 48, 2, 0xA0000, 96);     /* loader data adjoining -> merged usable */
    desc(2, 48, 6, 0x100000, 16);    /* runtime data reserved */
    desc(3, 48, 9, 0x110000, 2);     /* acpi reclaim */
    desc(4, 48, 10, 0x112000, 2);    /* nvs */
    desc(5, 48, 8, 0x114000, 1);     /* bad */
    desc(6, 48, 11, 0xFEE00000u, 1); /* mmio */
    CHECK(efi_map_convert(mapbuf, 48 * 7, 48, NULL, 0, out, 300, &n) == CONV_OK);
    CHECK(n == 6 && out[0].start == 0 && out[0].size == 0x100000 && out[0].kind == 1);
    CHECK(out[1].kind == 2 && out[2].kind == 3 && out[3].kind == 4 && out[4].kind == 5 && out[5].kind == 2);
    /* stride 40 and 64 read the same fields */
    desc(0, 40, 7, 0x4000, 4); desc(1, 40, 7, 0x9000, 4);
    CHECK(efi_map_convert(mapbuf, 80, 40, NULL, 0, out, 300, &n) == CONV_OK && n == 2);
    desc(0, 64, 7, 0x4000, 4); desc(1, 64, 7, 0x8000, 4);
    CHECK(efi_map_convert(mapbuf, 128, 64, NULL, 0, out, 300, &n) == CONV_OK && n == 1 && out[0].size == 0x8000);
    /* loader allocations are carved out of usable memory only */
    desc(0, 48, 2, 0x100000, 0x30);          /* LoaderData holding the kernel: usable class */
    desc(1, 48, 7, 0x2000000, 0x100);        /* conventional with handoff inside */
    CHECK(efi_map_convert(mapbuf, 96, 48, res, 2, out, 300, &n) == CONV_OK);
    CHECK(n == 4);
    CHECK(out[0].start == 0x100000 && out[0].size == 0x26000 && out[0].kind == 2);
    CHECK(out[1].start == 0x126000 && out[1].size == 0xA000 && out[1].kind == 1);
    CHECK(out[2].start == 0x2000000 && out[2].size == 0x3000 && out[2].kind == 2);
    CHECK(out[3].start == 0x2003000 && out[3].size == 0xFD000 && out[3].kind == 1);
    /* Reservations are an unordered set; overlapping entries are subtracted as a union. */
    {
        phys_range_t unordered[3] = {
            {0x3040000, 0x3050000},
            {0x3010000, 0x3020000},
            {0x3018000, 0x3030000}
        };
        desc(0, 48, 7, 0x3000000, 0x100);
        CHECK(efi_map_convert(mapbuf, 48, 48, unordered, 3, out, 300, &n) == CONV_OK);
        CHECK(n == 5);
        CHECK(out[0].start == 0x3000000 && out[0].size == 0x10000 && out[0].kind == 1);
        CHECK(out[1].start == 0x3010000 && out[1].size == 0x20000 && out[1].kind == 2);
        CHECK(out[2].start == 0x3030000 && out[2].size == 0x10000 && out[2].kind == 1);
        CHECK(out[3].start == 0x3040000 && out[3].size == 0x10000 && out[3].kind == 2);
        CHECK(out[4].start == 0x3050000 && out[4].size == 0xB0000 && out[4].kind == 1);
        unordered[0].end = unordered[0].start;
        CHECK(efi_map_convert(mapbuf, 48, 48, unordered, 3, out, 300, &n) == CONV_BAD_ARGS);
    }
    /* reserved override never touches non-usable kinds */
    desc(0, 48, 10, 0x100000, 0x30);
    CHECK(efi_map_convert(mapbuf, 48, 48, res, 2, out, 300, &n) == CONV_OK && n == 1 && out[0].kind == 4);
    /* reservation spanning two descriptors */
    desc(0, 48, 7, 0x100000, 0x10); desc(1, 48, 4, 0x110000, 0x20);
    CHECK(efi_map_convert(mapbuf, 96, 48, res, 2, out, 300, &n) == CONV_OK && n == 2);
    CHECK(out[0].kind == 2 && out[0].start == 0x100000 && out[0].size == 0x26000);
    CHECK(out[1].kind == 1 && out[1].start == 0x126000 && out[1].size == 0xA000);
    /* malformed */
    desc(0, 48, 7, 0x1000, 1);
    CHECK(efi_map_convert(mapbuf, 48, 39, NULL, 0, out, 300, &n) == CONV_BAD_DESC_SIZE);
    CHECK(efi_map_convert(mapbuf, 48, 4097, NULL, 0, out, 300, &n) == CONV_BAD_DESC_SIZE);
    CHECK(efi_map_convert(mapbuf, 48, 8, NULL, 0, out, 300, &n) == CONV_BAD_DESC_SIZE);
    CHECK(efi_map_convert(mapbuf, 0, 48, NULL, 0, out, 300, &n) == CONV_BAD_MAP_SIZE);
    CHECK(efi_map_convert(mapbuf, 50, 48, NULL, 0, out, 300, &n) == CONV_BAD_MAP_SIZE);
    CHECK(efi_map_convert(NULL, 48, 48, NULL, 0, out, 300, &n) == CONV_BAD_ARGS);
    CHECK(efi_map_convert(mapbuf, 48, 48, NULL, 1, out, 300, &n) == CONV_BAD_ARGS);
    desc(0, 48, 7, 0x1001, 1);
    CHECK(efi_map_convert(mapbuf, 48, 48, NULL, 0, out, 300, &n) == CONV_MISALIGNED);
    desc(0, 48, 7, 0x1000, 0);
    CHECK(efi_map_convert(mapbuf, 48, 48, NULL, 0, out, 300, &n) == CONV_ZERO_PAGES);
    desc(0, 48, 7, 0xFFFFFFFFFFFFF000ull, 2);
    CHECK(efi_map_convert(mapbuf, 48, 48, NULL, 0, out, 300, &n) == CONV_OVERFLOW);
    desc(0, 48, 7, 0, 0x2000000000000001ull);
    CHECK(efi_map_convert(mapbuf, 48, 48, NULL, 0, out, 300, &n) == CONV_OVERFLOW);
    /* capacity: 257 non-mergeable regions are refused (BootInfo allows 256) */
    for (i = 0; i < 257; i++) desc(i, 48, (i & 1) ? 7 : 6, (uint64_t)i * 0x10000, 1);
    CHECK(efi_map_convert(mapbuf, 48 * 257, 48, NULL, 0, out, 300, &n) == CONV_TOO_MANY);
    CHECK(efi_map_convert(mapbuf, 48 * 256, 48, NULL, 0, out, 300, &n) == CONV_OK && n == 256);
    CHECK(efi_map_convert(mapbuf, 48 * 10, 48, NULL, 0, out, 4, &n) == CONV_TOO_MANY);
    CHECK(conv_status_str(CONV_OVERFLOW) != NULL);
}

/* ---- BootInfo -------------------------------------------------------------------------------- */
static bootinfo_params_t good_params(void) {
    bootinfo_params_t p = {0x100000, 0x126000, 0x10019c, 0x1000, 3, 0x80000000ull, 0x3e8000, 0xF77E014};
    return p;
}

typedef struct { const char *name; euk_bootinfo_t bi; uint32_t nregions; } bi_case_t;
static bi_case_t cases[64];
static int ncases;
static void add_case(const char *name, const euk_bootinfo_t *bi, uint32_t n) {
    cases[ncases].name = name; cases[ncases].bi = *bi; cases[ncases].nregions = n; ncases++;
}

static void test_bootinfo(void) {
    euk_bootinfo_t b;
    bootinfo_params_t p = good_params();
    euk_region_t r[3] = {{0, 0x9F000, 1, 0}, {0x100000, 0x26000, 2, 0}, {0x126000, 0x1000000, 1, 0}};
    bootinfo_build(&b, &p);
    CHECK(b.magic == 0x424B5545 && b.version == 1 && b.arch == 1 && b.total_size == 88 + 3 * 24);
    CHECK(b.flags == 3 && sizeof b == 88);
    CHECK(bootinfo_validate(&b) == BI_OK);
    CHECK(regions_validate(r, 3) == BI_OK);
    add_case("valid_full", &b, 3);
    { euk_bootinfo_t c = b; c.magic ^= 1; CHECK(bootinfo_validate(&c) == BI_BAD_MAGIC); add_case("bad_magic", &c, 3); }
    { euk_bootinfo_t c = b; c.version = 2; CHECK(bootinfo_validate(&c) == BI_BAD_VERSION); add_case("bad_version", &c, 3); }
    { euk_bootinfo_t c = b; c.arch = 9; CHECK(bootinfo_validate(&c) == BI_BAD_ARCH); add_case("bad_arch", &c, 3); }
    { euk_bootinfo_t c = b; c.flags |= 4; CHECK(bootinfo_validate(&c) == BI_UNKNOWN_FLAGS); add_case("unknown_flags", &c, 3); }
    { euk_bootinfo_t c = b; c.total_size += 8; CHECK(bootinfo_validate(&c) == BI_BAD_TOTAL_SIZE); add_case("bad_total_size", &c, 3); }
    { euk_bootinfo_t c = b; c.memmap_count = 0; c.total_size = 88; CHECK(bootinfo_validate(&c) == BI_EMPTY_MEMMAP); add_case("empty_map", &c, 0); }
    { euk_bootinfo_t c = b; c.memmap_count = 257; c.total_size = 88 + 257 * 24; CHECK(bootinfo_validate(&c) == BI_TOO_MANY_REGIONS); add_case("too_many", &c, 3); }
    { euk_bootinfo_t c = b; c.memmap_count = UINT64_MAX; CHECK(bootinfo_validate(&c) == BI_RANGE_OVERFLOW); add_case("count_overflow", &c, 3); }
    { euk_bootinfo_t c = b; c.memmap_paddr = 0; CHECK(bootinfo_validate(&c) == BI_NULL_MEMMAP); add_case("null_map", &c, 3); }
    { euk_bootinfo_t c = b; c.memmap_paddr = 0x1004; CHECK(bootinfo_validate(&c) == BI_MISALIGNED_MEMMAP); add_case("misaligned_map", &c, 3); }
    { euk_bootinfo_t c = b; c.memmap_paddr = UINT64_MAX - 7; CHECK(bootinfo_validate(&c) == BI_RANGE_OVERFLOW); add_case("map_overflow", &c, 3); }
    { euk_bootinfo_t c = b; c.kernel_phys_start += 8; CHECK(bootinfo_validate(&c) == BI_KERNEL_MISALIGNED); add_case("kernel_misaligned", &c, 3); }
    { euk_bootinfo_t c = b; c.kernel_phys_end = c.kernel_phys_start; CHECK(bootinfo_validate(&c) == BI_KERNEL_RANGE); add_case("kernel_empty", &c, 3); }
    { euk_bootinfo_t c = b; c.kernel_entry = 0; CHECK(bootinfo_validate(&c) == BI_KERNEL_ENTRY); add_case("kernel_entry_zero", &c, 3); }
    { euk_bootinfo_t c = b; c.framebuffer_size = 0; CHECK(bootinfo_validate(&c) == BI_FRAMEBUFFER); add_case("fb_flag_without_size", &c, 3); }
    { euk_bootinfo_t c = b; c.flags &= ~1u; CHECK(bootinfo_validate(&c) == BI_FRAMEBUFFER); add_case("fb_size_without_flag", &c, 3); }
    { euk_bootinfo_t c = b; c.framebuffer_paddr += 8; CHECK(bootinfo_validate(&c) == BI_FRAMEBUFFER); add_case("fb_misaligned", &c, 3); }
    { euk_bootinfo_t c = b; c.framebuffer_paddr = 0xFFFFFFFFFFFFF000ull; c.framebuffer_size = 0x2000; CHECK(bootinfo_validate(&c) == BI_RANGE_OVERFLOW); add_case("fb_overflow", &c, 3); }
    { euk_bootinfo_t c = b; c.rsdp_paddr = 0; CHECK(bootinfo_validate(&c) == BI_RSDP); add_case("rsdp_flag_without_addr", &c, 3); }
    { euk_bootinfo_t c = b; c.flags &= ~2u; CHECK(bootinfo_validate(&c) == BI_RSDP); add_case("rsdp_addr_without_flag", &c, 3); }
    { /* no framebuffer, no rsdp */
        bootinfo_params_t q = p; euk_bootinfo_t c;
        q.framebuffer_size = 0; q.framebuffer_paddr = 0; q.rsdp_paddr = 0;
        bootinfo_build(&c, &q);
        CHECK(c.flags == 0 && c.framebuffer_paddr == 0 && c.rsdp_paddr == 0 && bootinfo_validate(&c) == BI_OK);
        add_case("valid_no_optional", &c, 3);
    }
    /* regions */
    CHECK(regions_validate(r, 0) == BI_EMPTY_MEMMAP);
    CHECK(regions_validate(r, 257) == BI_TOO_MANY_REGIONS);
    { euk_region_t z[1] = {{0x1000, 0, 1, 0}}; CHECK(regions_validate(z, 1) == BI_EMPTY_MEMMAP); }
    { euk_region_t o[1] = {{UINT64_MAX - 4, 16, 1, 0}}; CHECK(regions_validate(o, 1) == BI_RANGE_OVERFLOW); }
    CHECK(strcmp(bootinfo_status_str(BI_RSDP), "RsdpMismatch") == 0);
    /* padding bytes of the built header are zero (no uninitialised leak to the kernel) */
    { uint8_t raw[88]; memset(&b, 0xAA, sizeof b); bootinfo_build(&b, &p); memcpy(raw, &b, 88);
      CHECK(memcmp(raw + 20, "\0\0\0\0", 4) == 0); }
}

/* ---- RSDP ------------------------------------------------------------------------------------ */
static void fix20(uint8_t *p) { uint8_t s = 0; int i; p[8] = 0; for (i = 0; i < 20; i++) s += p[i]; p[8] = (uint8_t)-s; }
static void fix36(uint8_t *p) { uint8_t s = 0; int i; p[32] = 0; for (i = 0; i < 36; i++) s += p[i]; p[32] = (uint8_t)-s; }
static void test_rsdp(void) {
    uint8_t p[36];
    memset(p, 0, sizeof p);
    memcpy(p, "RSD PTR ", 8);
    p[15] = 0; fix20(p);
    CHECK(rsdp_valid(p, 36) && rsdp_valid(p, 20));
    CHECK(!rsdp_valid(p, 19));
    p[15] = 2; w32(p + 20, 36); fix20(p); fix36(p);
    CHECK(rsdp_valid(p, 36));
    CHECK(!rsdp_valid(p, 35));
    p[33] ^= 1; CHECK(!rsdp_valid(p, 36)); p[33] ^= 1;
    w32(p + 20, 40); fix36(p); CHECK(!rsdp_valid(p, 36));
    w32(p + 20, 8); fix36(p); CHECK(!rsdp_valid(p, 36));
    w32(p + 20, 36); fix36(p); p[3] = 'X'; CHECK(!rsdp_valid(p, 36));
    p[3] = ' '; p[0] = 'r'; CHECK(!rsdp_valid(p, 36));
}

static void test_arith(void) {
    uint64_t o;
    CHECK(checked_add_u64(1, 2, &o) && o == 3);
    CHECK(!checked_add_u64(UINT64_MAX, 1, &o));
    CHECK(checked_add_u64(UINT64_MAX, 0, &o) && o == UINT64_MAX);
    CHECK(checked_mul_u64(1ull << 31, 1ull << 31, &o) && o == (1ull << 62));
    CHECK(!checked_mul_u64(1ull << 32, 1ull << 32, &o));
    CHECK(checked_mul_u64(0, UINT64_MAX, &o) && o == 0);
}

static void write_blobs(const char *dir) {
    char path[512];
    FILE *m;
    int i;
    snprintf(path, sizeof path, "%s/manifest.txt", dir);
    m = fopen(path, "w");
    if (!m) { printf("cannot write manifest\n"); g_fail++; return; }
    for (i = 0; i < ncases; i++) {
        /* Layout the loader uses: BootInfo at offset 0, region array at +0x1000. */
        static uint8_t blob[0x3000];
        euk_region_t r[3] = {{0, 0x9F000, 1, 0}, {0x100000, 0x26000, 2, 0}, {0x126000, 0x1000000, 1, 0}};
        FILE *f;
        memset(blob, 0, sizeof blob);
        memcpy(blob, &cases[i].bi, sizeof cases[i].bi);
        memcpy(blob + 0x1000, r, cases[i].nregions > 3 ? sizeof r : cases[i].nregions * sizeof r[0]);
        snprintf(path, sizeof path, "%s/%02d_%s.bin", dir, i, cases[i].name);
        f = fopen(path, "wb");
        if (f) { fwrite(blob, 1, sizeof blob, f); fclose(f); }
        fprintf(m, "%02d_%s.bin %s %u\n", i, cases[i].name, bootinfo_status_str(bootinfo_validate(&cases[i].bi)), cases[i].nregions);
    }
    fclose(m);
    printf("wrote %d BootInfo blobs to %s\n", ncases, dir);
}

static int real_elf(const char *path) {
    FILE *f = fopen(path, "rb");
    static uint8_t buf[1 << 22];
    size_t n;
    elf_image_t im;
    elf_status_t s;
    if (!f) { printf("cannot open %s\n", path); return 1; }
    n = fread(buf, 1, sizeof buf, f);
    fclose(f);
    s = elf_parse(buf, n, &im);
    printf("real ELF %s: %s", path, elf_status_str(s));
    if (s == ELF_OK)
        printf(" loads=%u phys=%#llx-%#llx uefi_entry=%#llx", im.nloads, (unsigned long long)im.phys_lo,
               (unsigned long long)im.phys_hi, (unsigned long long)im.uefi_entry);
    printf("\n");
    return s == ELF_OK ? 0 : 2;
}

int main(int argc, char **argv) {
    const char *blobs = NULL, *elfpath = NULL;
    int i, rc = 0;
    for (i = 1; i + 1 < argc; i += 2) {
        if (!strcmp(argv[i], "--blobs")) blobs = argv[i + 1];
        else if (!strcmp(argv[i], "--elf")) elfpath = argv[i + 1];
    }
    test_arith();
    test_elf();
    test_convert();
    test_bootinfo();
    test_rsdp();
    if (blobs) write_blobs(blobs);
    if (elfpath) rc = real_elf(elfpath);
    printf("loader_core tests: %d checks passed, %d failed\n", g_pass, g_fail);
    return g_fail ? 1 : rc;
}
