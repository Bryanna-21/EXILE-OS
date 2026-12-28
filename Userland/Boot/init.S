/* Nebula native PID 1: launch the shell module and restart it after exit. */
.section .text
.global _start
.type _start, @function
_start:
.Lrestart:
    leaq .Lshell_name(%rip), %rdi
    movl $12, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1F9, %eax
    syscall
    testq %rax, %rax
    jle .Lretry
    movq %rax, %rdi
    leaq .Lexit_status(%rip), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FA, %eax
    syscall
.Lretry:
    movl $0x1F0, %eax
    syscall
    jmp .Lrestart

.section .rodata
.Lshell_name:
    .ascii "nebula-shell"
.section .bss
.align 8
.Lexit_status:
    .skip 8
