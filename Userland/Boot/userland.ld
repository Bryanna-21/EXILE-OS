ENTRY(_start)
PHDRS
{
    text PT_LOAD FLAGS(5);
    data PT_LOAD FLAGS(6);
}
SECTIONS
{
    . = 0x40000000;
    .text : ALIGN(4096)
    {
        *(.text*)
        *(.rodata*)
    } :text
    .data : ALIGN(4096)
    {
        *(.data*)
    } :data
    .bss : ALIGN(4096)
    {
        *(.bss*)
        *(COMMON)
    } :data
    /DISCARD/ :
    {
        *(.comment*)
        *(.note*)
        *(.eh_frame*)
    }
}
