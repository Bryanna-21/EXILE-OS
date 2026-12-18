ENTRY(_start)
PHDRS
{
    image PT_LOAD FLAGS(5);
}
SECTIONS
{
    . = 0x50000000;
    .text : ALIGN(4096)
    {
        *(.text*)
        *(.rodata*)
    } :image
    /DISCARD/ :
    {
        *(.comment*)
        *(.note*)
        *(.eh_frame*)
    }
}
