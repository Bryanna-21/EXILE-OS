/* EXILE UEFI loader for EUK. SPDX-License-Identifier: Apache-2.0
 *
 * Boot sequence (docs/UEFI_BOOT.md):
 *   1. locate and read \EUK\KERNEL.ELF from the volume the loader was started from
 *   2. validate the ELF64 image (loader_core.c) and require the EUK UEFI entry note
 *   3. allocate the kernel's link address range at its exact physical address and load it
 *   4. discover the GOP framebuffer and the ACPI RSDP
 *   5. allocate the BootInfo + memory-map handoff storage (below 1 GiB, the kernel's identity map)
 *   6. loop { GetMemoryMap; convert; build + validate BootInfo; ExitBootServices(key) }
 *      retrying with a fresh map when the firmware rejects a stale key
 *   7. cli; jump to the kernel's UEFI entry with RDI = BootInfo, RSI = BootInfo magic
 * Every firmware allocation is recorded; every failure before ExitBootServices releases them and
 * returns an error status to the firmware. After ExitBootServices nothing allocates.
 */
#include "efi.h"
#include "loader_core.h"

#if defined(EUK_FAULT_STALE_KEY) || defined(EUK_FAULT_ALLOC_COLLISION) || \
    defined(EUK_FAULT_BAD_MAP) || defined(EUK_FAULT_BAD_BOOTINFO)
#define EUK_FAULT_BUILD 1
#endif

/* ---- libc symbols the compiler may emit (kept trivial and non-recursive) --------------------- */
#define NOOPT __attribute__((optnone, used))
NOOPT void *memset(void *d, int c, size_t n) {
    uint8_t *p = d;
    while (n--) *p++ = (uint8_t)c;
    return d;
}
NOOPT void *memcpy(void *d, const void *s, size_t n) {
    uint8_t *p = d;
    const uint8_t *q = s;
    while (n--) *p++ = *q++;
    return d;
}
NOOPT void *memmove(void *d, const void *s, size_t n) {
    uint8_t *p = d;
    const uint8_t *q = s;
    if (p < q) {
        while (n--) *p++ = *q++;
    } else {
        p += n;
        q += n;
        while (n--) *--p = *--q;
    }
    return d;
}
NOOPT int memcmp(const void *a, const void *b, size_t n) {
    const uint8_t *p = a, *q = b;
    while (n--) {
        if (*p != *q) return *p < *q ? -1 : 1;
        p++;
        q++;
    }
    return 0;
}
/* The PE/COFF linker with /nodefaultlib needs this when floating point or large frames appear. */
int _fltused = 0;

/* ---- COM1 diagnostics (port I/O: valid before and after ExitBootServices) --------------------- */
static inline void outb(uint16_t port, uint8_t v) {
    __asm__ volatile("outb %0, %1" : : "a"(v), "Nd"(port));
}
static inline uint8_t inb(uint16_t port) {
    uint8_t v;
    __asm__ volatile("inb %1, %0" : "=a"(v) : "Nd"(port));
    return v;
}
static void serial_init(void) {
    outb(0x3F9, 0x00);
    outb(0x3FB, 0x80);
    outb(0x3F8, 0x01); /* divisor 1 = 115200 */
    outb(0x3F9, 0x00);
    outb(0x3FB, 0x03);
}
static void putc_(char c) {
    unsigned i;
    for (i = 0; i < 100000; i++)
        if (inb(0x3FD) & 0x20) break;
    outb(0x3F8, (uint8_t)c);
}
static void puts_(const char *s) {
    while (*s) putc_(*s++);
}
static void put_hex(uint64_t v) {
    int started = 0, sh;
    puts_("0x");
    for (sh = 60; sh >= 0; sh -= 4) {
        unsigned n = (unsigned)((v >> sh) & 0xF);
        if (n || started || sh == 0) {
            started = 1;
            putc_((char)(n < 10 ? '0' + n : 'a' + n - 10));
        }
    }
}
static void put_dec(uint64_t v) {
    char b[21];
    int i = 20;
    b[i] = 0;
    do {
        b[--i] = (char)('0' + v % 10);
        v /= 10;
    } while (v);
    puts_(&b[i]);
}
#define LOG(s) puts_("EUK-UEFI: " s "\n")

/* ---- allocation tracking ------------------------------------------------------------------- */
typedef struct {
    const char *what;
    uint64_t addr, bytes;
    uint32_t etype;
    int pool, live;
} alloc_rec_t;
static alloc_rec_t g_alloc[16];
static unsigned g_nalloc;
static EFI_BOOT_SERVICES *g_bs;
static int g_after_ebs;

static void log_alloc(const alloc_rec_t *a, const char *verb) {
    puts_("EUK-UEFI: ");
    puts_(verb);
    puts_(" ");
    puts_(a->what);
    puts_(a->pool ? " pool at " : " pages at ");
    put_hex(a->addr);
    puts_(" bytes=");
    put_hex(a->bytes);
    puts_(" type=");
    put_dec(a->etype);
    puts_("\n");
}
static alloc_rec_t *track(const char *what, uint64_t addr, uint64_t bytes, uint32_t etype, int pool) {
    alloc_rec_t *a;
    if (g_nalloc >= sizeof g_alloc / sizeof g_alloc[0]) return NULL;
    a = &g_alloc[g_nalloc++];
    a->what = what;
    a->addr = addr;
    a->bytes = bytes;
    a->etype = etype;
    a->pool = pool;
    a->live = 1;
    log_alloc(a, "alloc");
    return a;
}
static EFI_STATUS pages_alloc(EFI_ALLOCATE_TYPE type, uint32_t etype, uint64_t pages,
                              uint64_t *addr, const char *what) {
    EFI_STATUS st;
    if (g_after_ebs) return EFI_ABORTED; /* structurally impossible: nothing calls us after EBS */
    st = g_bs->AllocatePages(type, etype, pages, addr);
    if (EFI_IS_ERROR(st)) return st;
    if (!track(what, *addr, pages * EFI_PAGE_SIZE, etype, 0)) {
        g_bs->FreePages(*addr, pages);
        return EFI_OUT_OF_RESOURCES;
    }
    return EFI_SUCCESS;
}
static EFI_STATUS pool_alloc(uint64_t bytes, void **out, const char *what) {
    EFI_STATUS st;
    if (g_after_ebs) return EFI_ABORTED;
    st = g_bs->AllocatePool(EfiLoaderData, bytes, out);
    if (EFI_IS_ERROR(st)) return st;
    if (!track(what, (uint64_t)(uintptr_t)*out, bytes, EfiLoaderData, 1)) {
        g_bs->FreePool(*out);
        return EFI_OUT_OF_RESOURCES;
    }
    return EFI_SUCCESS;
}
static void release(void *addr_or_pages) {
    unsigned i;
    for (i = 0; i < g_nalloc; i++) {
        alloc_rec_t *a = &g_alloc[i];
        if (a->live && a->addr == (uint64_t)(uintptr_t)addr_or_pages) {
            if (a->pool) g_bs->FreePool((void *)(uintptr_t)a->addr);
            else g_bs->FreePages(a->addr, a->bytes / EFI_PAGE_SIZE);
            a->live = 0;
            log_alloc(a, "free");
            return;
        }
    }
}
/* Releases everything still owned by the loader. Only legal before ExitBootServices. */
static void release_all(void) {
    unsigned i;
    if (g_after_ebs) return;
    for (i = g_nalloc; i-- > 0;) {
        alloc_rec_t *a = &g_alloc[i];
        if (!a->live) continue;
        if (a->pool) g_bs->FreePool((void *)(uintptr_t)a->addr);
        else g_bs->FreePages(a->addr, a->bytes / EFI_PAGE_SIZE);
        a->live = 0;
        log_alloc(a, "free");
    }
}

static EFI_STATUS fail(const char *stage, const char *why, EFI_STATUS st) {
    puts_("EUK-UEFI: FAIL: ");
    puts_(stage);
    puts_(": ");
    puts_(why);
    puts_(" (status=");
    put_hex(st);
    puts_(")\n");
    release_all();
#ifdef EUK_UEFI_TEST_EXIT
    __asm__ volatile("outl %0, %1" : : "a"((uint32_t)0x11), "Nd"((uint16_t)0xF4));
#endif
    return st ? st : EFI_LOAD_ERROR;
}

static int guid_eq(const EFI_GUID *a, const EFI_GUID *b) {
    return memcmp(a, b, sizeof *a) == 0;
}

/* ---- kernel file ---------------------------------------------------------------------------- */
static const CHAR16 kKernelPath[] = u"\\EUK\\KERNEL.ELF";
#define KERNEL_MAX_FILE (KERNEL_MAX_BYTES + 0x100000ull)

static EFI_STATUS read_kernel(EFI_HANDLE image, uint8_t **buf, uint64_t *len) {
    static const EFI_GUID li_guid = EFI_LOADED_IMAGE_GUID, fs_guid = EFI_SIMPLE_FILE_SYSTEM_GUID,
                          fi_guid = EFI_FILE_INFO_GUID;
    EFI_LOADED_IMAGE_PROTOCOL *li = NULL;
    EFI_SIMPLE_FILE_SYSTEM_PROTOCOL *fs = NULL;
    EFI_FILE_PROTOCOL *root = NULL, *file = NULL;
    uint64_t info_buf[96 / 8 * 8]; /* 768 bytes, 8-aligned */
    UINTN info_size = sizeof info_buf, got;
    EFI_FILE_INFO *fi = (EFI_FILE_INFO *)info_buf;
    void *data = NULL;
    EFI_STATUS st;

    st = g_bs->HandleProtocol(image, &li_guid, (void **)&li);
    if (EFI_IS_ERROR(st) || !li) return fail("kernel", "loaded-image protocol", st);
    st = g_bs->HandleProtocol(li->DeviceHandle, &fs_guid, (void **)&fs);
    if (EFI_IS_ERROR(st) || !fs) return fail("kernel", "boot volume has no file system", st);
    st = fs->OpenVolume(fs, &root);
    if (EFI_IS_ERROR(st) || !root) return fail("kernel", "open volume", st);
    st = root->Open(root, &file, kKernelPath, EFI_FILE_MODE_READ, 0);
    if (EFI_IS_ERROR(st) || !file) {
        root->Close(root);
        return fail("kernel", "\\EUK\\KERNEL.ELF not found", st);
    }
    st = file->GetInfo(file, &fi_guid, &info_size, info_buf);
    if (EFI_IS_ERROR(st)) {
        file->Close(file);
        root->Close(root);
        return fail("kernel", "file info", st);
    }
    *len = fi->FileSize;
    if (*len == 0 || *len > KERNEL_MAX_FILE) {
        file->Close(file);
        root->Close(root);
        return fail("kernel", "kernel file size out of range", EFI_LOAD_ERROR);
    }
    st = pool_alloc(*len, &data, "kernel file buffer");
    if (EFI_IS_ERROR(st)) {
        file->Close(file);
        root->Close(root);
        return fail("kernel", "cannot allocate file buffer", st);
    }
    got = (UINTN)*len;
    st = file->Read(file, &got, data);
    file->Close(file);
    root->Close(root);
    if (EFI_IS_ERROR(st) || got != *len) return fail("kernel", "short or failed read", st);
    *buf = data;
    puts_("EUK-UEFI: kernel file found \\EUK\\KERNEL.ELF size=");
    put_dec(*len);
    puts_("\n");
    return EFI_SUCCESS;
}

/* ---- loading ------------------------------------------------------------------------------ */
static EFI_STATUS load_kernel(const uint8_t *file, const elf_image_t *img) {
    uint64_t addr = img->phys_lo, pages = (img->phys_hi - img->phys_lo) / EFI_PAGE_SIZE, i;
    EFI_STATUS st;
#ifdef EUK_FAULT_ALLOC_COLLISION
    {
        /* Fault injection: occupy the kernel's range first so the firmware itself refuses it. */
        uint64_t squat = addr;
        puts_("EUK-UEFI: FAULT INJECTION: pre-allocating the kernel range\n");
        st = pages_alloc(AllocateAddress, EfiLoaderData, pages, &squat, "fault squatter");
        if (EFI_IS_ERROR(st)) return fail("fault", "could not place the squatter", st);
    }
#endif
    st = pages_alloc(AllocateAddress, EfiLoaderCode, pages, &addr, "kernel image");
    if (EFI_IS_ERROR(st)) return fail("load", "kernel physical range not available", st);
    /* EfiLoaderCode keeps the pages executable under firmware NX policies; the loader reports the
     * range to the kernel as Reserved, not as free memory. */
    memset((void *)(uintptr_t)addr, 0, (size_t)(pages * EFI_PAGE_SIZE));
    for (i = 0; i < img->nloads; i++) {
        const elf_load_t *l = &img->load[i];
        memcpy((void *)(uintptr_t)l->paddr, file + l->offset, (size_t)l->filesz);
        puts_("EUK-UEFI: segment ");
        put_dec(i);
        puts_(" paddr=");
        put_hex(l->paddr);
        puts_(" filesz=");
        put_hex(l->filesz);
        puts_(" memsz=");
        put_hex(l->memsz);
        puts_(" flags=");
        put_dec(l->flags);
        puts_("\n");
    }
    for (i = 0; i < img->nloads; i++) {
        const elf_load_t *l = &img->load[i];
        if (memcmp((const void *)(uintptr_t)l->paddr, file + l->offset, (size_t)l->filesz) != 0)
            return fail("load", "segment verification mismatch", EFI_COMPROMISED_DATA);
    }
    LOG("kernel segments loaded and verified");
    return EFI_SUCCESS;
}

/* ---- platform discovery ------------------------------------------------------------------- */
static void find_framebuffer(uint64_t *base, uint64_t *size) {
    static const EFI_GUID gop_guid = EFI_GOP_GUID;
    EFI_GRAPHICS_OUTPUT_PROTOCOL *gop = NULL;
    EFI_STATUS st;
    uint64_t end;
    *base = *size = 0;
    st = g_bs->LocateProtocol(&gop_guid, NULL, (void **)&gop);
    if (EFI_IS_ERROR(st) || !gop || !gop->Mode || !gop->Mode->Info) {
        LOG("GOP not available: no framebuffer reported");
        return;
    }
    if (gop->Mode->Info->PixelFormat >= EFI_PIXEL_BLT_ONLY) {
        LOG("GOP is blt-only: no linear framebuffer reported");
        return;
    }
    if (gop->Mode->FrameBufferBase == 0 || gop->Mode->FrameBufferSize == 0 ||
        gop->Mode->FrameBufferBase % 4096 != 0 ||
        !checked_add_u64(gop->Mode->FrameBufferBase, gop->Mode->FrameBufferSize, &end)) {
        LOG("GOP framebuffer unusable (null, empty, unaligned or overflowing): omitted");
        return;
    }
    *base = gop->Mode->FrameBufferBase;
    *size = gop->Mode->FrameBufferSize;
    puts_("EUK-UEFI: GOP framebuffer base=");
    put_hex(*base);
    puts_(" size=");
    put_hex(*size);
    puts_("\n");
}

static uint64_t find_rsdp(EFI_SYSTEM_TABLE *st) {
    static const EFI_GUID acpi20 = EFI_ACPI_20_GUID, acpi10 = EFI_ACPI_10_GUID;
    UINTN i;
    int pass;
    for (pass = 0; pass < 2; pass++) { /* prefer the ACPI 2.0+ pointer */
        for (i = 0; i < st->NumberOfTableEntries; i++) {
            const EFI_CONFIGURATION_TABLE *t = &st->ConfigurationTable[i];
            if (!guid_eq(&t->VendorGuid, pass == 0 ? &acpi20 : &acpi10)) continue;
            uint64_t addr;
            if (!t->VendorTable) continue;
            addr = (uint64_t)(uintptr_t)t->VendorTable;
            /* The kernel's UEFI adapter can read only the first GiB identity map. An optional
             * firmware pointer outside that window must not be advertised as a usable handoff. */
            if (addr < EFI_PAGE_SIZE || addr >= KERNEL_MAX_PHYS ||
                KERNEL_MAX_PHYS - addr < 36) {
                LOG("RSDP candidate outside kernel identity map: ignored");
                continue;
            }
            if (rsdp_valid((const uint8_t *)(uintptr_t)addr, 36)) {
                puts_("EUK-UEFI: ACPI RSDP at ");
                put_hex(addr);
                puts_(pass == 0 ? " (ACPI 2.0+)\n" : " (ACPI 1.0)\n");
                return addr;
            }
            LOG("RSDP candidate failed validation: ignored");
        }
    }
    LOG("no valid ACPI RSDP: flag clear");
    return 0;
}

/* ---- handoff ------------------------------------------------------------------------------ */
__attribute__((noreturn)) static void jump_kernel(uint64_t entry, uint64_t info) {
    /* Entered by JMP: no return address, interrupts off, DF clear. RDI/RSI per UEFI_HANDOFF.md. */
    __asm__ volatile("cli\n\tcld\n\tjmp *%[e]"
                     :
                     : "D"(info), "S"((uint64_t)EUK_BOOTINFO_MAGIC), [e] "r"(entry)
                     : "memory");
    __builtin_unreachable();
}

#define HANDOFF_PAGES 3u /* page 0: BootInfo (88 B); pages 1-2: up to 256 x 24 B regions */
#define HANDOFF_MAP_OFFSET 0x1000u

EFI_STATUS efi_main(EFI_HANDLE image, EFI_SYSTEM_TABLE *st) {
    uint8_t *file = NULL;
    uint64_t file_len = 0, handoff = 0, fb_base, fb_size, rsdp;
    elf_image_t img;
    elf_status_t es;
    EFI_STATUS s;
    euk_bootinfo_t *bi;
    euk_region_t *regions;
    uint8_t *mapbuf = NULL;
    uint64_t mapcap = 0;
    unsigned attempt;
    phys_range_t reserved[2];

    serial_init();
    LOG("EXILE UEFI loader start");
    if (!st || !st->BootServices) return EFI_LOAD_ERROR;
    g_bs = st->BootServices;
    g_bs->SetWatchdogTimer(0, 0, 0, NULL); /* the default 5-minute watchdog must not fire */

    s = read_kernel(image, &file, &file_len);
    if (EFI_IS_ERROR(s)) return s;

    es = elf_parse(file, file_len, &img);
    if (es != ELF_OK) return fail("elf", elf_status_str(es), EFI_LOAD_ERROR);
    puts_("EUK-UEFI: ELF validated loads=");
    put_dec(img.nloads);
    puts_(" phys=");
    put_hex(img.phys_lo);
    puts_("-");
    put_hex(img.phys_hi);
    puts_(" uefi_entry=");
    put_hex(img.uefi_entry);
    puts_("\n");

    s = load_kernel(file, &img);
    if (EFI_IS_ERROR(s)) return s;
    release(file); /* the file buffer is no longer needed; the image now lives at its link address */
    file = NULL;

    find_framebuffer(&fb_base, &fb_size);
    rsdp = find_rsdp(st);

    s = pages_alloc(AllocateMaxAddress, EfiLoaderData, HANDOFF_PAGES, &(uint64_t){KERNEL_MAX_PHYS - 1},
                    "bootinfo+memmap handoff");
    if (EFI_IS_ERROR(s)) return fail("handoff", "cannot allocate handoff storage below 1 GiB", s);
    handoff = g_alloc[g_nalloc - 1].addr;
    bi = (euk_bootinfo_t *)(uintptr_t)handoff;
    regions = (euk_region_t *)(uintptr_t)(handoff + HANDOFF_MAP_OFFSET);
    memset((void *)(uintptr_t)handoff, 0, HANDOFF_PAGES * EFI_PAGE_SIZE);
    if (handoff + HANDOFF_PAGES * EFI_PAGE_SIZE > KERNEL_MAX_PHYS)
        return fail("handoff", "storage above the kernel identity map", EFI_LOAD_ERROR);

    /* The loader's own allocations must not be reported as free memory (sorted, disjoint). */
    reserved[0].start = img.phys_lo;
    reserved[0].end = img.phys_hi;
    reserved[1].start = handoff;
    reserved[1].end = handoff + HANDOFF_PAGES * EFI_PAGE_SIZE;
    if (reserved[1].start < reserved[0].start) {
        phys_range_t t = reserved[0];
        reserved[0] = reserved[1];
        reserved[1] = t;
    }

    for (attempt = 1; attempt <= 8; attempt++) {
        UINTN size = 0, key = 0, dsz = 0;
        uint32_t dver = 0, nreg = 0;
        bootinfo_params_t p;
        bootinfo_status_t bs_;
        conv_status_t cs;

        s = g_bs->GetMemoryMap(&size, NULL, &key, &dsz, &dver);
        if (s != EFI_BUFFER_TOO_SMALL) return fail("memmap", "size probe", s);
        /* Checked page-rounded capacity, with room for 16 descriptors added by allocation. */
        {
            uint64_t required = 0;
            cs = efi_map_buffer_capacity((uint64_t)size, (uint64_t)dsz, &required);
            if (cs != CONV_OK)
                return fail("memmap", conv_status_str(cs), EFI_COMPROMISED_DATA);
            if (required > mapcap) {
                if (mapbuf) release(mapbuf);
                mapcap = required;
                s = pool_alloc(mapcap, (void **)&mapbuf, "firmware memory-map buffer");
                if (EFI_IS_ERROR(s)) return fail("memmap", "cannot allocate map buffer", s);
            }
        }
        size = (UINTN)mapcap;
        s = g_bs->GetMemoryMap(&size, (EFI_MEMORY_DESCRIPTOR *)mapbuf, &key, &dsz, &dver);
        if (s == EFI_BUFFER_TOO_SMALL) {
            LOG("memory map grew while reading: retrying with a larger buffer");
            mapcap = 0;
            continue;
        }
        if (EFI_IS_ERROR(s)) return fail("memmap", "GetMemoryMap", s);
        if (dver < 1) return fail("memmap", "unsupported descriptor version", EFI_UNSUPPORTED);
        puts_("EUK-UEFI: memory map acquired attempt=");
        put_dec(attempt);
        puts_(" bytes=");
        put_dec(size);
        puts_(" descsize=");
        put_dec(dsz);
        puts_(" version=");
        put_dec(dver);
        puts_(" key=");
        put_hex(key);
        puts_("\n");
#ifdef EUK_FAULT_BAD_MAP
        puts_("EUK-UEFI: FAULT INJECTION: corrupting the descriptor size\n");
        dsz = 8;
#endif
        cs = efi_map_convert((const uint8_t *)mapbuf, size, dsz, reserved, 2, regions,
                             EUK_MAX_REGIONS, &nreg);
        if (cs != CONV_OK) return fail("memmap", conv_status_str(cs), EFI_COMPROMISED_DATA);
        {
            /* Serial record of the conversion: kind 1 usable, 2 reserved, 3 ACPI reclaim,
             * 4 ACPI NVS, 5 bad (memmap_norm.rs numbering). Logged on the final attempt only. */
            uint32_t k;
            for (k = 0; k < nreg; k++) {
                puts_("EUK-UEFI: region ");
                put_dec(k);
                puts_(" start=");
                put_hex(regions[k].start);
                puts_(" size=");
                put_hex(regions[k].size);
                puts_(" kind=");
                put_dec(regions[k].kind);
                puts_("\n");
            }
        }
        if ((bs_ = regions_validate(regions, nreg)) != BI_OK)
            return fail("memmap", bootinfo_status_str(bs_), EFI_COMPROMISED_DATA);

        p.kernel_start = img.phys_lo;
        p.kernel_end = img.phys_hi;
        p.kernel_entry = img.uefi_entry;
        p.memmap_paddr = handoff + HANDOFF_MAP_OFFSET;
        p.memmap_count = nreg;
        p.framebuffer_paddr = fb_base;
        p.framebuffer_size = fb_size;
        p.rsdp_paddr = rsdp;
        bootinfo_build(bi, &p);
        if ((bs_ = bootinfo_validate(bi)) != BI_OK)
            return fail("bootinfo", bootinfo_status_str(bs_), EFI_COMPROMISED_DATA);
        puts_("EUK-UEFI: BootInfo v1 built at ");
        put_hex(handoff);
        puts_(" regions=");
        put_dec(nreg);
        puts_(" flags=");
        put_dec(bi->flags);
        puts_("\n");
#ifdef EUK_FAULT_BAD_BOOTINFO
        puts_("EUK-UEFI: FAULT INJECTION: corrupting BootInfo.total_size after validation\n");
        bi->total_size += 8;
#endif
#ifdef EUK_FAULT_STALE_KEY
        if (attempt == 1) {
            /* Fault injection: any allocation changes the memory map, so this key is now stale. */
            void *junk = NULL;
            puts_("EUK-UEFI: FAULT INJECTION: allocating after GetMemoryMap to stale the key\n");
            g_bs->AllocatePool(EfiLoaderData, 64, &junk);
        }
#endif
        s = g_bs->ExitBootServices(image, key);
        if (!EFI_IS_ERROR(s)) {
            g_after_ebs = 1; /* from here no allocation or boot-service call is possible */
            g_bs = NULL;
            __asm__ volatile("cli" ::: "memory");
            puts_("EUK-UEFI: ExitBootServices ok attempts=");
            put_dec(attempt);
            puts_("\n");
            puts_("EUK-UEFI: allocations tracked=");
            put_dec(g_nalloc);
            puts_("\nEUK-UEFI: jumping to EUK UEFI entry ");
            put_hex(bi->kernel_entry);
            puts_("\n");
            jump_kernel(bi->kernel_entry, handoff);
        }
        if (s == EFI_INVALID_PARAMETER) {
            puts_("EUK-UEFI: ExitBootServices rejected a stale map key (status=");
            put_hex(s);
            puts_("); acquiring a fresh map\n");
            continue;
        }
        return fail("exit", "ExitBootServices failed", s);
    }
    return fail("exit", "memory map never stabilised after 8 attempts", EFI_ABORTED);
}
