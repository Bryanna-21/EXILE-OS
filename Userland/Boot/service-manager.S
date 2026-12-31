/* Trusted background service manager. PID 1 launches this image once at boot. */
.section .text
.global _start
.type _start, @function
_start:
    xorq %rdi, %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    /* Exit only after the supervisor has reconciled every managed service. */
    movq %rax, %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1F1, %eax
    syscall
    ud2

.section .note.GNU-stack,"",@progbits
