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
#ifdef EUK_HIGH_HALF
    mov $boot_stack_top, %esp
#else
    mov $stack_top, %esp
#endif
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
#if defined(EUK_SMP) || defined(EUK_HIGH_HALF) || defined(EUK_K2_TRAP)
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
#ifdef EUK_HIGH_HALF
    /* Bootstrap alias for the high-half build: PML4[511] -> pdpt_hi[510] -> the same PD, so
     * 0xFFFFFFFF80000000 + p aliases physical p for the first GiB. Replaced by U2's own tables. */
    mov $pdpt_hi, %eax
    or $3, %eax
    mov %eax, pml4 + 511 * 8
    mov $pd, %eax
    or $3, %eax
    mov %eax, pdpt_hi + 510 * 8
#endif
#if defined(EUK_SMP) || defined(EUK_K2_TRAP)
    /* PDPT[3] covers 3..4 GiB. SMP maps the full uncached window; K2 maps only the
     * standard IOAPIC/HPET (0xFEC00000) and local-APIC (0xFEE00000) 2 MiB windows. */
    mov $pd_high, %eax
    or $3, %eax
    mov %eax, pdpt + 24
#ifdef EUK_SMP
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
#else
    /* Present, writable, 2 MiB, PWT+PCD, NX. All other PD entries remain unmapped. */
    movl $0xfec0009b, pd_high + 502 * 8
    movl $0x80000000, pd_high + 502 * 8 + 4
    movl $0xfee0009b, pd_high + 503 * 8
    movl $0x80000000, pd_high + 503 * 8 + 4
#endif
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
#ifdef EUK_HIGH_HALF
    /* Still running low. Pass the Multiboot arguments in registers and jump to the high half
     * through the bootstrap alias; the high stack and the 64-bit GDT are set up there. */
    mov saved_magic(%rip), %edi
    mov saved_info(%rip), %esi
    movabs $high_entry, %rax
    jmp *%rax
#else
    lea stack_top(%rip), %rsp
    xor %rbp, %rbp
    mov saved_magic(%rip), %edi
    mov saved_info(%rip), %esi
    call kernel_main
4:  cli
    hlt
    jmp 4b
#endif
#ifdef EUK_HIGH_HALF
.section .boot.rodata,"a"
#else
.section .rodata,"a"
#endif
.align 8
gdt:
    .quad 0, 0x00af9a000000ffff, 0x00cf92000000ffff
gdt_ptr:
    .word 23
    .long gdt
msg_magic: .asciz "EUK FAIL: boot magic\n"
msg_cpu: .asciz "EUK FAIL: CPU features\n"
#ifdef EUK_HIGH_HALF
.section .boot.bss,"aw",@nobits
#else
.section .bss,"aw",@nobits
#endif
.align 4
saved_magic: .skip 4
saved_info: .skip 4
.align 4096
pml4: .skip 4096
pdpt: .skip 4096
pd: .skip 4096
#ifdef EUK_HIGH_HALF
pdpt_hi: .skip 4096
.align 16
boot_stack: .skip 16384
boot_stack_top:
#endif
#if defined(EUK_SMP) || defined(EUK_K2_TRAP)
pd_high: .skip 4096
#endif
#ifdef EUK_SMP
.global euk_lapic_pde
.set euk_lapic_pde, pd_high + 503 * 8
#endif
#ifdef EUK_HIGH_HALF
/* The kernel's own stack lives in .kstack; linker_high.ld puts an unmapped guard page below it. */
.section .kstack,"aw",@nobits
.align 4096
#ifdef EUK_K3_RUNTIME
/* The opt-in K3 process loader builds two address spaces before switching to thread stacks. */
kstack: .skip 262144
#else
kstack: .skip 65536
#endif
.section .text,"ax",@progbits
.code64
high_entry:
    movabs $__hh_stack_top, %rsp
    xor %rbp, %rbp
    lgdt gdt_ptr64(%rip)
    call kernel_main
7:  cli
    hlt
    jmp 7b
.section .rodata,"a"
.align 8
gdt_high:
    .quad 0, 0x00af9a000000ffff, 0x00cf92000000ffff
gdt_ptr64:
    .word 23
    .quad gdt_high
#else
#ifdef EUK_VM_SELFTEST
/* The exhaustive inactive-VM fault sweep needs a larger test-only boot stack. */
.align 16
stack: .skip 262144
#else
.align 16
stack: .skip 65536
#endif
stack_top:
#endif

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
#ifdef EUK_UEFI
/* ---- UEFI entry adapter (Mission U1) ----------------------------------------------------------
 * Entered by the EUK UEFI loader AFTER ExitBootServices, in 64-bit long mode, with the firmware's
 * page tables and GDT still live (the kernel must not rely on either, nor on any firmware
 * service). Register-level contract (docs/UEFI_HANDOFF.md):
 *   RDI = physical address of the loader's BootInfo v1 object (8-byte aligned, < 1 GiB)
 *   RSI = 0x424B5545 (BootInfo magic; sanity check that the loader and kernel agree)
 *   interrupts disabled, direction flag clear, entered by JMP (no return address); any stack
 *   the loader had is abandoned.
 * The adapter then: initialises COM1; installs EUK's own GDT; switches to the kernel's
 * statically reserved stack; rebuilds the SAME supervisor-only 1 GiB identity map the Multiboot
 * path builds (pml4/pdpt/pd below, 2 MiB pages) and loads it into CR3; sets CR0/CR4 to the state
 * the Rust code needs (no EM/TS, MP, WP, OSFXSR, OSXMMEXCPT, global pages off so the switch
 * flushes everything); then calls kernel_main_uefi(RDI). This is not a new or partial address
 * space: it is the bootstrap map every EUK boot already uses.
 */
.section .text.uefi,"ax",@progbits
.code64
.global euk_uefi_entry
.type euk_uefi_entry,@function
euk_uefi_entry:
    cli
    cld
    mov %rdi, %r12
    mov %rsi, %r13
    /* COM1: 115200 8N1, no interrupts (same sequence as the Multiboot entry). */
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
    mov $0x424b5545, %eax
    cmp %rax, %r13
    jne uefi_bad_magic
    lgdt uefi_gdt_ptr(%rip)
    mov $16, %ax
    mov %ax, %ds
    mov %ax, %es
    mov %ax, %ss
    xor %eax, %eax
    mov %ax, %fs
    mov %ax, %gs
    pushq $8
    lea 1f(%rip), %rax
    push %rax
    lretq
1:
    lea stack_top(%rip), %rsp
    xor %ebp, %ebp
    /* Zero then fill the three bootstrap table pages. */
    lea pml4(%rip), %rdi
    mov $1536, %ecx
    xor %eax, %eax
    rep stosq
    lea pdpt(%rip), %rax
    or $3, %rax
    mov %rax, pml4(%rip)
    lea pd(%rip), %rax
    or $3, %rax
    mov %rax, pdpt(%rip)
    lea pd(%rip), %rdx
    xor %ecx, %ecx
2:
    mov %rcx, %rax
    shl $21, %rax
    or $0x83, %rax
    mov %rax, (%rdx,%rcx,8)
    inc %ecx
    cmp $512, %ecx
    jne 2b
    mov %cr4, %rax
    or $0x620, %rax
    and $~0x80, %rax
    mov %rax, %cr4
    mov %cr0, %rax
    and $~0xc, %rax
    or $0x10002, %rax
    mov %rax, %cr0
    lea pml4(%rip), %rax
    mov %rax, %cr3
    fninit
    sub $8, %rsp
    movl $0x1f80, (%rsp)
    ldmxcsr (%rsp)
    add $8, %rsp
    mov %r12, %rdi
    call kernel_main_uefi
3:  cli
    hlt
    jmp 3b
uefi_bad_magic:
    lea msg_uefi_magic(%rip), %rsi
4:
    lodsb
    test %al, %al
    jz 6f
    mov %al, %bl
    mov $100000, %ecx
5:
    mov $0x3fd, %dx
    in %dx, %al
    test $0x20, %al
    jnz 7f
    loop 5b
    jmp 6f
7:
    mov $0x3f8, %dx
    mov %bl, %al
    out %al, %dx
    jmp 4b
6:
#ifdef TEST_EXIT
    mov $0xf4, %dx
    mov $0x11, %eax
    out %eax, %dx
#endif
    cli
    hlt
    jmp 6b
.size euk_uefi_entry, . - euk_uefi_entry

.section .rodata,"a"
.p2align 3
uefi_gdt_ptr:
    .word 23
    .quad gdt
msg_uefi_magic: .asciz "EUK FAIL: uefi handoff magic\n"

/* ELF note the loader requires: name "EUK", type 0x4B554501, desc = {u32 abi=1, u32 0, u64 entry}.
 * A kernel image without it (the default Multiboot build) is refused by the loader. */
.section .note.euk.uefi,"a",@note
.p2align 2
.long 4, 16, 0x4B554501
.asciz "EUK"
.long 1, 0
.quad euk_uefi_entry
#endif

.section .note.GNU-stack,"",@progbits
