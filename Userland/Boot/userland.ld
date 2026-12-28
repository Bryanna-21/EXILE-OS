ENTRY(_start)
PHDRS
{
    image PT_LOAD FLAGS(7);
}
SECTIONS
{
    . = 0x40000000;
    .text : ALIGN(4096)
    {
        *(.text*)
        *(.rodata*)
    } :image
    .data : ALIGN(4096)
    {
        *(.data*)
    } :image
    .bss : ALIGN(4096)
    {
        *(.bss*)
        *(COMMON)
    } :image
    /DISCARD/ :
    {
        *(.comment*)
        *(.note*)
        *(.eh_frame*)
    }
}
