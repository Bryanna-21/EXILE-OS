/* EUK UEFI loader: firmware-independent logic. SPDX-License-Identifier: Apache-2.0
 * See loader_core.h. No libc: only byte loops, so the same file builds freestanding for UEFI. */
#include "loader_core.h"

int checked_add_u64(uint64_t a, uint64_t b, uint64_t *out) {
    if (a > UINT64_MAX - b) return 0;
    *out = a + b;
    return 1;
}
int checked_mul_u64(uint64_t a, uint64_t b, uint64_t *out) {
    if (b != 0 && a > UINT64_MAX / b) return 0;
    *out = a * b;
    return 1;
}

static uint16_t rd16(const uint8_t *p) { return (uint16_t)(p[0] | (uint16_t)p[1] << 8); }
static uint32_t rd32(const uint8_t *p) {
    return (uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24;
}
static uint64_t rd64(const uint8_t *p) { return (uint64_t)rd32(p) | (uint64_t)rd32(p + 4) << 32; }
static uint64_t page_down(uint64_t v) { return v & ~(uint64_t)0xFFF; }

/* ---- BootInfo ----------------------------------------------------------------------------- */
const char *bootinfo_status_str(bootinfo_status_t s) {
    switch (s) {
    case BI_OK: return "Ok";
    case BI_BAD_MAGIC: return "BadMagic";
    case BI_BAD_VERSION: return "UnsupportedVersion";
    case BI_BAD_ARCH: return "BadArch";
    case BI_UNKNOWN_FLAGS: return "UnknownFlags";
    case BI_BAD_TOTAL_SIZE: return "BadTotalSize";
    case BI_EMPTY_MEMMAP: return "EmptyMemmap";
    case BI_TOO_MANY_REGIONS: return "TooManyRegions";
    case BI_NULL_MEMMAP: return "NullMemmap";
    case BI_MISALIGNED_MEMMAP: return "MisalignedMemmap";
    case BI_RANGE_OVERFLOW: return "RangeOverflow";
    case BI_KERNEL_MISALIGNED: return "KernelRangeMisaligned";
    case BI_KERNEL_RANGE: return "KernelRangeInvalid";
    case BI_KERNEL_ENTRY: return "KernelEntryInvalid";
    case BI_FRAMEBUFFER: return "FramebufferMismatch";
    case BI_RSDP: return "RsdpMismatch";
    }
    return "Unknown";
}

bootinfo_status_t bootinfo_validate(const euk_bootinfo_t *b) {
    uint64_t array_bytes, total, end;
    if (b->magic != EUK_BOOTINFO_MAGIC) return BI_BAD_MAGIC;
    if (b->version != EUK_BOOTINFO_VERSION) return BI_BAD_VERSION;
    if (b->arch != EUK_ARCH_X86_64 && b->arch != EUK_ARCH_AARCH64) return BI_BAD_ARCH;
    if (b->flags & ~EUK_KNOWN_FLAGS) return BI_UNKNOWN_FLAGS;
    if (!checked_mul_u64(b->memmap_count, EUK_REGION_SIZE, &array_bytes)) return BI_RANGE_OVERFLOW;
    if (!checked_add_u64(EUK_BOOTINFO_SIZE, array_bytes, &total)) return BI_RANGE_OVERFLOW;
    if (total > 0xFFFFFFFFull || b->total_size != (uint32_t)total) return BI_BAD_TOTAL_SIZE;
    if (b->memmap_count == 0) return BI_EMPTY_MEMMAP;
    if (b->memmap_count > EUK_MAX_REGIONS) return BI_TOO_MANY_REGIONS;
    if (b->memmap_paddr == 0) return BI_NULL_MEMMAP;
    if (b->memmap_paddr % 8 != 0) return BI_MISALIGNED_MEMMAP;
    if (!checked_add_u64(b->memmap_paddr, array_bytes, &end)) return BI_RANGE_OVERFLOW;
    if (b->kernel_phys_start % 4096 != 0 || b->kernel_phys_end % 4096 != 0)
        return BI_KERNEL_MISALIGNED;
    if (b->kernel_phys_start >= b->kernel_phys_end) return BI_KERNEL_RANGE;
    if (b->kernel_entry == 0) return BI_KERNEL_ENTRY;
    {
        int fb = (b->flags & EUK_FLAG_FRAMEBUFFER) != 0;
        if (fb != (b->framebuffer_size != 0)) return BI_FRAMEBUFFER;
        if (fb) {
            if (b->framebuffer_paddr == 0 || b->framebuffer_paddr % 4096 != 0) return BI_FRAMEBUFFER;
            if (!checked_add_u64(b->framebuffer_paddr, b->framebuffer_size, &end))
                return BI_RANGE_OVERFLOW;
        }
    }
    {
        int acpi = (b->flags & EUK_FLAG_ACPI_RSDP) != 0;
        if (acpi != (b->rsdp_paddr != 0)) return BI_RSDP;
    }
    return BI_OK;
}

bootinfo_status_t regions_validate(const euk_region_t *r, uint64_t count) {
    uint64_t i, end;
    if (count == 0) return BI_EMPTY_MEMMAP;
    if (count > EUK_MAX_REGIONS) return BI_TOO_MANY_REGIONS;
    for (i = 0; i < count; i++) {
        if (r[i].size == 0) return BI_EMPTY_MEMMAP;
        if (!checked_add_u64(r[i].start, r[i].size, &end)) return BI_RANGE_OVERFLOW;
    }
    return BI_OK;
}

void bootinfo_build(euk_bootinfo_t *out, const bootinfo_params_t *p) {
    uint8_t *raw = (uint8_t *)out;
    size_t i;
    for (i = 0; i < sizeof *out; i++) raw[i] = 0; /* padding bytes are zero too */
    out->magic = EUK_BOOTINFO_MAGIC;
    out->version = EUK_BOOTINFO_VERSION;
    out->arch = EUK_ARCH_X86_64;
    out->total_size = (uint32_t)(EUK_BOOTINFO_SIZE + p->memmap_count * EUK_REGION_SIZE);
    out->flags = 0;
    out->memmap_paddr = p->memmap_paddr;
    out->memmap_count = p->memmap_count;
    out->kernel_phys_start = p->kernel_start;
    out->kernel_phys_end = p->kernel_end;
    out->kernel_entry = p->kernel_entry;
    if (p->framebuffer_size != 0) {
        out->flags |= EUK_FLAG_FRAMEBUFFER;
        out->framebuffer_paddr = p->framebuffer_paddr;
        out->framebuffer_size = p->framebuffer_size;
    }
    if (p->rsdp_paddr != 0) {
        out->flags |= EUK_FLAG_ACPI_RSDP;
        out->rsdp_paddr = p->rsdp_paddr;
    }
}

/* ---- ELF ---------------------------------------------------------------------------------- */
#define PT_LOAD 1u
#define PT_DYNAMIC 2u
#define PT_INTERP 3u
#define PT_NOTE 4u
#define PF_X 1u
#define PF_W 2u
#define PHDR_SIZE 56u

const char *elf_status_str(elf_status_t s) {
    switch (s) {
    case ELF_OK: return "ok";
    case ELF_TOO_SMALL: return "file shorter than an ELF header";
    case ELF_BAD_MAGIC: return "bad ELF magic";
    case ELF_BAD_CLASS: return "not ELF64";
    case ELF_BAD_ENDIAN: return "not little-endian";
    case ELF_BAD_VERSION: return "unsupported ELF version";
    case ELF_BAD_TYPE: return "not a static executable (ET_EXEC)";
    case ELF_BAD_MACHINE: return "not x86-64";
    case ELF_BAD_PHENT: return "bad ELF or program-header entry size";
    case ELF_BAD_ALIGN: return "invalid PT_LOAD alignment";
    case ELF_BAD_FLAGS: return "unsupported PT_LOAD flags";
    case ELF_PH_RANGE: return "program headers outside the file";
    case ELF_NO_LOAD: return "no PT_LOAD segment";
    case ELF_TOO_MANY_LOADS: return "too many PT_LOAD segments";
    case ELF_SEG_FILE_RANGE: return "segment data outside the file";
    case ELF_SEG_SIZE: return "segment file size exceeds memory size";
    case ELF_SEG_OVERFLOW: return "segment address range overflows";
    case ELF_SEG_BELOW_MIN: return "segment below 1 MiB";
    case ELF_SEG_ABOVE_MAX: return "segment above the kernel identity map";
    case ELF_SEG_NOT_IDENTITY: return "segment vaddr != paddr";
    case ELF_SEG_OVERLAP: return "overlapping segments";
    case ELF_SEG_WX: return "writable and executable segment";
    case ELF_DYNAMIC: return "dynamic or interpreted ELF";
    case ELF_IMAGE_TOO_LARGE: return "image larger than the 64 MiB limit";
    case ELF_NO_UEFI_NOTE: return "kernel has no EUK UEFI entry note";
    case ELF_BAD_NOTE: return "malformed EUK UEFI entry note";
    case ELF_ENTRY_NOT_EXEC: return "UEFI entry is not inside an executable segment";
    }
    return "unknown";
}

static elf_status_t scan_notes(const uint8_t *file, uint64_t off, uint64_t size, int *found,
                               uint64_t *entry) {
    uint64_t pos = 0, name_end, desc_end, namesz, descsz;
    const uint8_t *n = file + off;
    while (size - pos >= 12) {
        uint32_t type;
        namesz = rd32(n + pos);
        descsz = rd32(n + pos + 4);
        type = rd32(n + pos + 8);
        name_end = 12 + ((namesz + 3) & ~(uint64_t)3);
        desc_end = name_end + ((descsz + 3) & ~(uint64_t)3);
        if (name_end > size - pos || desc_end > size - pos) return ELF_BAD_NOTE;
        if (type == NT_EUK_UEFI_ENTRY && namesz == 4 && n[pos + 12] == 'E' &&
            n[pos + 13] == 'U' && n[pos + 14] == 'K' && n[pos + 15] == 0) {
            const uint8_t *d = n + pos + name_end;
            if (*found || descsz != 16) return ELF_BAD_NOTE;
            if (rd32(d) != 1 || rd32(d + 4) != 0) return ELF_BAD_NOTE;
            *entry = rd64(d + 8);
            *found = 1;
        }
        pos += desc_end;
    }
    return ELF_OK;
}

elf_status_t elf_parse(const uint8_t *f, uint64_t len, elf_image_t *out) {
    uint64_t phoff, phend, i, j, lo = UINT64_MAX, hi = 0, entry = 0, end;
    uint32_t phnum;
    int found = 0;
    size_t z;
    for (z = 0; z < sizeof *out; z++) ((uint8_t *)out)[z] = 0;
    if (len < 64) return ELF_TOO_SMALL;
    if (f[0] != 0x7F || f[1] != 'E' || f[2] != 'L' || f[3] != 'F') return ELF_BAD_MAGIC;
    if (f[4] != 2) return ELF_BAD_CLASS;
    if (f[5] != 1) return ELF_BAD_ENDIAN;
    if (f[6] != 1 || rd32(f + 20) != 1) return ELF_BAD_VERSION;
    if (rd16(f + 16) != 2) return ELF_BAD_TYPE;
    if (rd16(f + 18) != 62) return ELF_BAD_MACHINE;
    if (rd16(f + 52) != 64 || rd16(f + 54) != PHDR_SIZE) return ELF_BAD_PHENT;
    phnum = rd16(f + 56);
    phoff = rd64(f + 32);
    if (phnum == 0) return ELF_NO_LOAD;
    if (phoff < 64 || (phoff & 7) != 0 ||
        !checked_add_u64(phoff, (uint64_t)phnum * PHDR_SIZE, &phend) || phend > len)
        return ELF_PH_RANGE;
    for (i = 0; i < phnum; i++) {
        const uint8_t *ph = f + phoff + i * PHDR_SIZE;
        uint32_t type = rd32(ph), flags = rd32(ph + 4);
        uint64_t off = rd64(ph + 8), vaddr = rd64(ph + 16), paddr = rd64(ph + 24);
        uint64_t filesz = rd64(ph + 32), memsz = rd64(ph + 40), align = rd64(ph + 48), e;
        if (type == PT_DYNAMIC || type == PT_INTERP) return ELF_DYNAMIC;
        if (type != PT_LOAD) continue;
        /* Validate sizes before the zero-memory fast path: filesz>0/memsz==0 is malformed. */
        if (filesz > memsz) return ELF_SEG_SIZE;
        if (memsz == 0) continue;
        if (out->nloads == ELF_MAX_LOADS) return ELF_TOO_MANY_LOADS;
        if (flags & ~7u) return ELF_BAD_FLAGS;
        if (align > 1 && ((align & (align - 1)) != 0 ||
                          (vaddr & (align - 1)) != (off & (align - 1))))
            return ELF_BAD_ALIGN;
        if (!checked_add_u64(off, filesz, &e) || e > len) return ELF_SEG_FILE_RANGE;
        if (!checked_add_u64(paddr, memsz, &e)) return ELF_SEG_OVERFLOW;
        if (vaddr != paddr) return ELF_SEG_NOT_IDENTITY;
        if (paddr < KERNEL_MIN_PHYS) return ELF_SEG_BELOW_MIN;
        if (e > KERNEL_MAX_PHYS) return ELF_SEG_ABOVE_MAX;
        if ((flags & PF_W) && (flags & PF_X)) return ELF_SEG_WX;
        out->load[out->nloads].offset = off;
        out->load[out->nloads].filesz = filesz;
        out->load[out->nloads].paddr = paddr;
        out->load[out->nloads].memsz = memsz;
        out->load[out->nloads].flags = flags;
        out->nloads++;
        if (paddr < lo) lo = paddr;
        if (e > hi) hi = e;
    }
    if (out->nloads == 0) return ELF_NO_LOAD;
    for (i = 0; i < out->nloads; i++)
        for (j = i + 1; j < out->nloads; j++) {
            uint64_t ai = out->load[i].paddr, ae = ai + out->load[i].memsz;
            uint64_t bi = out->load[j].paddr, be = bi + out->load[j].memsz;
            if (ai < be && bi < ae) return ELF_SEG_OVERLAP;
        }
    lo = page_down(lo);
    if (!checked_add_u64(hi, 0xFFF, &end)) return ELF_SEG_OVERFLOW;
    hi = page_down(end);
    if (hi > KERNEL_MAX_PHYS) return ELF_SEG_ABOVE_MAX;
    if (hi - lo > KERNEL_MAX_BYTES) return ELF_IMAGE_TOO_LARGE;
    out->phys_lo = lo;
    out->phys_hi = hi;
    for (i = 0; i < phnum; i++) {
        const uint8_t *ph = f + phoff + i * PHDR_SIZE;
        uint64_t off, filesz, e;
        elf_status_t s;
        if (rd32(ph) != PT_NOTE) continue;
        off = rd64(ph + 8);
        filesz = rd64(ph + 32);
        if (!checked_add_u64(off, filesz, &e) || e > len) return ELF_BAD_NOTE;
        s = scan_notes(f, off, filesz, &found, &entry);
        if (s != ELF_OK) return s;
    }
    if (!found) return ELF_NO_UEFI_NOTE;
    for (i = 0; i < out->nloads; i++) {
        const elf_load_t *l = &out->load[i];
        if ((l->flags & PF_X) && entry >= l->paddr && entry - l->paddr < l->filesz) {
            out->uefi_entry = entry;
            return ELF_OK;
        }
    }
    return ELF_ENTRY_NOT_EXEC;
}

/* ---- EFI memory map ----------------------------------------------------------------------- */
conv_status_t efi_map_buffer_capacity(uint64_t map_bytes, uint64_t desc_size, uint64_t *capacity) {
    uint64_t slack, needed, rounded;
    if (capacity == NULL) return CONV_BAD_ARGS;
    *capacity = 0;
    if (desc_size < 40 || desc_size > 4096) return CONV_BAD_DESC_SIZE;
    if (map_bytes == 0) return CONV_BAD_MAP_SIZE;
    if (!checked_mul_u64(desc_size, 16, &slack) ||
        !checked_add_u64(map_bytes, slack, &needed) ||
        !checked_add_u64(needed, 4095, &rounded))
        return CONV_OVERFLOW;
    *capacity = rounded & ~(uint64_t)4095;
    if (*capacity < needed) return CONV_OVERFLOW;
    return CONV_OK;
}

const char *conv_status_str(conv_status_t s) {
    switch (s) {
    case CONV_OK: return "ok";
    case CONV_BAD_ARGS: return "bad arguments";
    case CONV_BAD_DESC_SIZE: return "descriptor size out of range";
    case CONV_BAD_MAP_SIZE: return "map size is not a whole number of descriptors";
    case CONV_MISALIGNED: return "descriptor start not page aligned";
    case CONV_ZERO_PAGES: return "descriptor with zero pages";
    case CONV_OVERFLOW: return "descriptor range overflows";
    case CONV_TOO_MANY: return "more than 256 regions after merging";
    }
    return "unknown";
}

/* UEFI memory types after ExitBootServices:
 *   conventional, loader code/data and boot-services code/data are ordinary RAM  -> usable
 *   runtime services, MMIO, port space, PAL, persistent, unaccepted, reserved,
 *   and every OS/OEM/unknown type                                                  -> reserved
 *   ACPI reclaim -> 3, ACPI NVS -> 4, unusable (defective) -> 5 (memmap_norm.rs numbering). */
uint32_t efi_type_to_kind(uint32_t t) {
    switch (t) {
    case 1: case 2: case 3: case 4: case 7: return EUK_KIND_USABLE;
    case 8: return EUK_KIND_BAD;
    case 9: return EUK_KIND_ACPI_RECLAIM;
    case 10: return EUK_KIND_ACPI_NVS;
    default: return EUK_KIND_RESERVED;
    }
}

typedef struct {
    euk_region_t *out;
    uint32_t cap, n;
} emitter_t;

static conv_status_t emit(emitter_t *e, uint64_t start, uint64_t end, uint32_t kind) {
    if (end <= start) return CONV_OK;
    if (e->n != 0) {
        euk_region_t *l = &e->out[e->n - 1];
        if (l->kind == kind && l->start + l->size == start) {
            l->size += end - start;
            return CONV_OK;
        }
    }
    if (e->n >= e->cap || e->n >= EUK_MAX_REGIONS) return CONV_TOO_MANY;
    e->out[e->n].start = start;
    e->out[e->n].size = end - start;
    e->out[e->n].kind = kind;
    e->out[e->n].pad = 0;
    e->n++;
    return CONV_OK;
}

/* Emit one usable EFI descriptor after subtracting the UNION of reserved ranges.
 * Reservation order is not an API contract: callers may supply ranges in any order,
 * and overlapping reservations must never cause a previously reserved byte to be
 * re-emitted as usable. The repeated scan is bounded by nreserved and avoids a
 * variable-sized stack allocation in this freestanding loader. */
static conv_status_t emit_carved(emitter_t *em, uint64_t start, uint64_t end,
                                 const phys_range_t *reserved, uint32_t nreserved) {
    uint64_t cur = start;
    while (cur < end) {
        uint64_t next_start = end, cover_end = cur;
        uint32_t i;
        int covering = 0;

        for (i = 0; i < nreserved; i++) {
            uint64_t rs = reserved[i].start, re = reserved[i].end;
            if (re <= cur || rs >= end) continue;
            if (rs <= cur) {
                if (re > cover_end) cover_end = re;
                covering = 1;
            } else if (rs < next_start) {
                next_start = rs;
            }
        }

        if (!covering) {
            if (next_start == end)
                return emit(em, cur, end, EUK_KIND_USABLE);
            {
                conv_status_t s = emit(em, cur, next_start, EUK_KIND_USABLE);
                if (s != CONV_OK) return s;
            }
            cur = next_start;
            continue;
        }

        /* Close over every overlapping or adjacent reservation, independent of order. */
        for (;;) {
            uint64_t previous = cover_end;
            for (i = 0; i < nreserved; i++) {
                uint64_t rs = reserved[i].start, re = reserved[i].end;
                if (rs <= cover_end && re > cover_end && re > cur) cover_end = re;
            }
            if (cover_end == previous) break;
        }
        if (cover_end > end) cover_end = end;
        {
            conv_status_t s = emit(em, cur, cover_end, EUK_KIND_RESERVED);
            if (s != CONV_OK) return s;
        }
        cur = cover_end;
    }
    return CONV_OK;
}

conv_status_t efi_map_convert(const uint8_t *map, uint64_t map_bytes, uint64_t desc_size,
                              const phys_range_t *reserved, uint32_t nreserved,
                              euk_region_t *out, uint32_t capacity, uint32_t *count) {
    emitter_t em;
    uint64_t n, i;
    uint32_t r;
    if (map == NULL || out == NULL || count == NULL || (nreserved != 0 && reserved == NULL))
        return CONV_BAD_ARGS;
    *count = 0;
    if (desc_size < 40 || desc_size > 4096) return CONV_BAD_DESC_SIZE;
    if (map_bytes == 0 || map_bytes % desc_size != 0) return CONV_BAD_MAP_SIZE;
    for (r = 0; r < nreserved; r++)
        if (reserved[r].end <= reserved[r].start) return CONV_BAD_ARGS;
    em.out = out;
    em.cap = capacity;
    em.n = 0;
    n = map_bytes / desc_size;
    for (i = 0; i < n; i++) {
        const uint8_t *d = map + i * desc_size;
        uint32_t kind = efi_type_to_kind(rd32(d));
        uint64_t start = rd64(d + 8), pages = rd64(d + 24), size, end, cur;
        conv_status_t s;
        if (pages == 0) return CONV_ZERO_PAGES;
        if (start % 4096 != 0) return CONV_MISALIGNED;
        if (!checked_mul_u64(pages, 4096, &size) || !checked_add_u64(start, size, &end))
            return CONV_OVERFLOW;
        cur = start;
        if (kind == EUK_KIND_USABLE) {
            /* Carve out all loader-owned allocations, regardless of order or overlap. */
            s = emit_carved(&em, start, end, reserved, nreserved);
        } else {
            s = emit(&em, cur, end, kind);
        }
        if (s != CONV_OK) return s;
    }
    *count = em.n;
    return CONV_OK;
}

/* ---- RSDP --------------------------------------------------------------------------------- */
int rsdp_valid(const uint8_t *p, uint64_t avail) {
    static const char sig[8] = {'R', 'S', 'D', ' ', 'P', 'T', 'R', ' '};
    uint64_t i, len;
    uint8_t sum = 0;
    if (avail < 20) return 0;
    for (i = 0; i < 8; i++)
        if (p[i] != (uint8_t)sig[i]) return 0;
    for (i = 0; i < 20; i++) sum = (uint8_t)(sum + p[i]);
    if (sum != 0) return 0;
    if (p[15] >= 2) {
        if (avail < 36) return 0;
        len = rd32(p + 20);
        if (len < 36 || len > avail) return 0;
        sum = 0;
        for (i = 0; i < len; i++) sum = (uint8_t)(sum + p[i]);
        if (sum != 0) return 0;
    }
    return 1;
}
