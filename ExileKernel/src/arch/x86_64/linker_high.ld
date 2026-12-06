/* EUK high-half layout (Mission U2, build.py --high-half only). SPDX-License-Identifier: Apache-2.0
 *
 * Physical load layout (what GRUB places, from p_paddr):  1 MiB: [boot text][boot rodata][boot bss]
 * then the kernel proper. Virtual layout of the kernel proper: VMA = LMA + 0xFFFFFFFF80000000.
 * Only the 32-bit Multiboot entry, its GDT and the bootstrap page tables are linked low
 * (VMA == LMA); everything else runs at its high address. The bootstrap tables (entry.S) alias
 * the first GiB at 0xFFFFFFFF80000000 so the entry code can jump to the high half; U2 then
 * replaces them with its own tables.
 *
 * __kernel_start/__kernel_end keep their existing meaning for the physical-memory reservation:
 * they are the PHYSICAL bounds of the whole image.
 */
ENTRY(_start)
__hh_base = 0xFFFFFFFF80000000;
PHDRS {
    btext   PT_LOAD FLAGS(5);
    brodata PT_LOAD FLAGS(4);
    bdata   PT_LOAD FLAGS(6);
    text    PT_LOAD FLAGS(5);
    rodata  PT_LOAD FLAGS(4);
    data    PT_LOAD FLAGS(6);
}
SECTIONS {
    . = 1M;
    __hh_phys_start = .;
    .boot.text : {
        KEEP(*(.multiboot))
        *(.text.boot)
    } :btext
    . = ALIGN(4096);
    .boot.rodata : { *(.boot.rodata) } :brodata
    . = ALIGN(4096);
    .boot.bss (NOLOAD) : { *(.boot.bss) } :bdata
    . = ALIGN(4096);
    __hh_boot_end = .;

    . = __hh_base + __hh_boot_end;
    .text : AT(ADDR(.text) - __hh_base) {
        __hh_text_start = .;
        *(.text .text.*)
        . = ALIGN(4096);
        __hh_text_end = .;
    } :text
    .rodata : AT(ADDR(.rodata) - __hh_base) {
        __hh_rodata_start = .;
        *(.rodata .rodata.*)
        . = ALIGN(4096);
        __hh_rodata_end = .;
    } :rodata
    .data : AT(ADDR(.data) - __hh_base) {
        __hh_data_start = .;
        *(.data .data.*) *(.got .got.*)
    } :data
    .bss : AT(ADDR(.bss) - __hh_base) {
        *(.bss .bss.*) *(COMMON)
        . = ALIGN(4096);
    } :data
    /* One unmapped guard page directly below the kernel stack (U2 never maps it). */
    .kstack (NOLOAD) : AT(ADDR(.kstack) - __hh_base) {
        __hh_guard_start = .;
        . += 4096;
        __hh_stack_bottom = .;
        KEEP(*(.kstack))
        . = ALIGN(4096);
        __hh_stack_top = .;
    } :data

    __hh_phys_end = __hh_stack_top - __hh_base;
    __kernel_start = __hh_phys_start;
    __kernel_end = __hh_phys_end;
    __text_start = __hh_text_start;
    __text_end = __hh_text_end;
    ASSERT(__hh_phys_end < 16M, "EUK high-half image exceeds the reserved bootstrap prefix")
    ASSERT(__hh_stack_top - __hh_stack_bottom >= 16K, "kernel stack smaller than 16 KiB")
    ASSERT(__hh_boot_end <= 0x200000, "boot part must fit the first 2 MiB window")
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
