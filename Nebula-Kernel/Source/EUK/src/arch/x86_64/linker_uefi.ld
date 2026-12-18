/* UEFI-capable image layout (Mission U1): identical to linker.ld plus a kept PT_NOTE that
 * advertises the 64-bit UEFI entry to the EUK loader. The default build keeps using linker.ld. */
ENTRY(_start)
PHDRS { text PT_LOAD FLAGS(5); rodata PT_LOAD FLAGS(4); data PT_LOAD FLAGS(6); note PT_NOTE FLAGS(4); }
SECTIONS {
    . = 1M;
    __kernel_start = .;
    .text : {
        __text_start = .;
        KEEP(*(.multiboot))
        *(.text.boot)
        *(.text .text.*)
        __text_end = .;
    } :text
    . = ALIGN(4096);
    .rodata : { *(.rodata .rodata.*) } :rodata
    .note.euk : { KEEP(*(.note.euk.uefi)) } :rodata :note
    . = ALIGN(4096);
    .data : { *(.data .data.*) *(.got .got.*) } :data
    .bss : { *(.bss .bss.*) *(COMMON) } :data
    __kernel_end = ALIGN(4096);
    ASSERT(. < 16M, "EUK bootstrap exceeds reserved prefix")
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
