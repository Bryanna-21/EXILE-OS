/* EUK Multiboot v1 bootstrap. SPDX-License-Identifier: Apache-2.0 */
.section .multiboot,"a"
.align 4
.long 0x1badb002, 3, -(0x1badb002 + 3)
.section .text.boot,"ax"
.code32
.global _start
_start:
    cli
    cld
    mov $stack_top, %esp
    mov %eax, saved_magic
    mov %ebx, saved_info
    /* COM1: 115200 8N1, no interrupts. */
    mov $0x3f9, %dx
    xor %eax, %eax
    out %al, %dx
    mov $0x3fb, %dx
    mov $0x80, %al
    out %al, %dx
    mov $0x3f8, %dx
    mov $1, %al
    out %al, %dx
    mov $0x3f9, %dx
    xor %al, %al
    out %al, %dx
    mov $0x3fb, %dx
    mov $3, %al
    out %al, %dx
#ifdef FAULT_MAGIC
    movl $0, saved_magic
#endif
    cmpl $0x2badb002, saved_magic
    jne bad_magic
    /* Verify CPUID is available before executing it. */
    pushfl
    pop %eax
    mov %eax, %ecx
    xor $0x200000, %eax
    push %eax
    popfl
    pushfl
    pop %eax
    push %ecx
    popfl
    xor %ecx, %eax
    test $0x200000, %eax
    jz bad_cpu
    mov $1, %eax
    cpuid
    /* PSE, MSR, PAE, SSE, SSE2. */
    and $0x06000068, %edx
    cmp $0x06000068, %edx
    jne bad_cpu
    mov $0x80000000, %eax
    cpuid
    cmp $0x80000001, %eax
    jb bad_cpu
    mov $0x80000001, %eax
    cpuid
#ifdef FAULT_CPU
    xor %edx, %edx
#endif
    and $0x20100000, %edx
    cmp $0x20100000, %edx
    jne bad_cpu
    /* Initialize every table entry explicitly; never depend on stale BSS. */
#ifdef FAULT_TABLE_DIRTY
    mov $pml4, %edi
    mov $3072, %ecx
    mov $0xffffffff, %eax
    rep stosl
#endif
    mov $pml4, %edi
#ifdef EUK_SMP
    mov $4096, %ecx
#else
    mov $3072, %ecx
#endif
    xor %eax, %eax
    rep stosl
    /* Build a supervisor-only 1 GiB map. */
    mov $pdpt, %eax
    or $3, %eax
    mov %eax, pml4
    mov $pd, %eax
    or $3, %eax
    mov %eax, pdpt
    xor %ecx, %ecx
1:
    mov %ecx, %eax
    shl $21, %eax
    or $0x83, %eax
    mov %eax, pd(,%ecx,8)
    inc %ecx
    cmp $512, %ecx
    jne 1b
#ifdef EUK_SMP
    /* Map 3..4 GiB as uncached supervisor MMIO (PCD|PWT): local APIC (0xFEE00000), I/O APIC and
     * the 32-bit PCI window. RAM never reaches here (QEMU runs with < 3 GiB). */
    mov $pd_high, %eax
    or $3, %eax
    mov %eax, pdpt + 24
    xor %ecx, %ecx
6:
    mov %ecx, %eax
    shl $21, %eax
    add $0xc0000000, %eax
    or $0x9b, %eax
    mov %eax, pd_high(,%ecx,8)
    inc %ecx
    cmp $512, %ecx
    jne 6b
#endif
    lgdt gdt_ptr
    mov %cr4, %eax
    or $0x620, %eax
    mov %eax, %cr4
    mov $pml4, %eax
    mov %eax, %cr3
    mov $0xc0000080, %ecx
    rdmsr
    or $0x900, %eax
    wrmsr
    mov %cr0, %eax
    and $0xfffffffb, %eax
    or $0x80010002, %eax
    mov %eax, %cr0
    ljmp $8, $long_entry
bad_magic:
    mov $msg_magic, %esi
    jmp fail32
bad_cpu:
    mov $msg_cpu, %esi
fail32:
    lodsb
    test %al, %al
    jz exit32
    mov %al, %bl
    mov $100000, %ecx
2:
    mov $0x3fd, %dx
    in %dx, %al
    test $0x20, %al
    jnz 5f
    loop 2b
    jmp fail32
5:
    mov $0x3f8, %dx
    mov %bl, %al
    out %al, %dx
    jmp fail32
exit32:
#ifdef TEST_EXIT
    mov $0xf4, %dx
    mov $0x11, %eax
    out %eax, %dx
#endif
3:  hlt
    jmp 3b
.code64
long_entry:
    mov $16, %ax
    mov %ax, %ds
    mov %ax, %es
    mov %ax, %ss
    xor %eax, %eax
    mov %ax, %fs
    mov %ax, %gs
    lea stack_top(%rip), %rsp
    xor %rbp, %rbp
    mov saved_magic(%rip), %edi
    mov saved_info(%rip), %esi
    call kernel_main
4:  cli
    hlt
    jmp 4b
.section .rodata,"a"
.align 8
gdt:
    .quad 0, 0x00af9a000000ffff, 0x00cf92000000ffff
gdt_ptr:
    .word 23
    .long gdt
msg_magic: .asciz "EUK FAIL: boot magic\n"
msg_cpu: .asciz "EUK FAIL: CPU features\n"
.section .bss,"aw",@nobits
.align 4
saved_magic: .skip 4
saved_info: .skip 4
.align 4096
pml4: .skip 4096
pdpt: .skip 4096
pd: .skip 4096
#ifdef EUK_SMP
pd_high: .skip 4096
.global euk_lapic_pde
.set euk_lapic_pde, pd_high + 503 * 8
#endif
.align 16
stack: .skip 65536
stack_top:

#ifdef EUK_SMP
/* ---- Application-processor trampoline (Mission C5) ------------------------------------------
 * The BSP copies [ap_tramp_start, ap_tramp_end) to physical 0x8000 and starts an AP with a SIPI
 * whose vector is 0x08. The AP begins in real mode at CS:IP = 0x0800:0000. Every address inside
 * is computed as AP_BASE + (label - ap_tramp_start), so the code is correct at its run address,
 * not its link address. The parameter block at ap_param_block is written by the BSP before each
 * SIPI: {u32 cr3; u32 cpu_index; u64 stack_top}. One AP at a time uses it.
 * Path: real mode -> 32-bit protected (temporary GDT) -> PAE + the BSP's page tables + EFER.LME
 * -> paging -> 64-bit code -> euk_ap_main(cpu_index) on the AP's own stack (SysV ABI).
 */
.set AP_BASE, 0x8000
.section .rodata.ap,"a",@progbits
.p2align 4
.global ap_tramp_start
ap_tramp_start:
.code16
    cli
    cld
    mov %cs, %ax
    mov %ax, %ds
    lgdtl (ap_gdt_ptr - ap_tramp_start)
    mov %cr0, %eax
    or $1, %eax
    mov %eax, %cr0
    ljmpl $0x08, $(AP_BASE + ap_pm - ap_tramp_start)
.code32
ap_pm:
    mov $0x10, %ax
    mov %ax, %ds
    mov %ax, %es
    mov %ax, %ss
    mov %ax, %fs
    mov %ax, %gs
    mov %cr4, %eax
    or $0x620, %eax
    mov %eax, %cr4
    mov (AP_BASE + ap_param_block - ap_tramp_start), %eax
    mov %eax, %cr3
    mov $0xc0000080, %ecx
    rdmsr
    or $0x900, %eax
    wrmsr
    mov %cr0, %eax
    and $0xfffffffb, %eax
    or $0x80010002, %eax
    mov %eax, %cr0
    ljmpl $0x18, $(AP_BASE + ap_lm - ap_tramp_start)
.code64
ap_lm:
    mov $0x10, %ax
    mov %ax, %ds
    mov %ax, %es
    mov %ax, %ss
    xor %eax, %eax
    mov %ax, %fs
    mov %ax, %gs
    mov (AP_BASE + ap_param_block - ap_tramp_start + 8), %rsp
    mov (AP_BASE + ap_param_block - ap_tramp_start + 4), %edi
    xor %ebp, %ebp
    mov $euk_ap_main, %rax
    call *%rax
7:  cli
    hlt
    jmp 7b
.p2align 3
ap_gdt:
    .quad 0
    .quad 0x00cf9a000000ffff
    .quad 0x00cf92000000ffff
    .quad 0x00af9a000000ffff
ap_gdt_ptr:
    .word 31
    .long AP_BASE + ap_gdt - ap_tramp_start
.p2align 3
.global ap_param_block
ap_param_block:
    .long 0
    .long 0
    .quad 0
.global ap_tramp_end
ap_tramp_end:

/* Interrupt entry wrapper: saves and restores the x87/SSE state around the Rust dispatcher so
 * handlers may use SSE and the interrupted thread's FPU state is never disturbed. exceptions.S
 * calls `euk_trap_dispatch`; the Rust function is euk_trap_dispatch_inner in SMP builds. */
.section .text,"ax",@progbits
.code64
.global euk_trap_dispatch
.type euk_trap_dispatch,@function
euk_trap_dispatch:
    push %rbp
    mov %rsp, %rbp
    sub $512, %rsp
    and $-16, %rsp
    fxsave64 (%rsp)
    call euk_trap_dispatch_inner
    fxrstor64 (%rsp)
    mov %rbp, %rsp
    pop %rbp
    ret
.size euk_trap_dispatch, . - euk_trap_dispatch
#endif
.section .note.GNU-stack,"",@progbits
