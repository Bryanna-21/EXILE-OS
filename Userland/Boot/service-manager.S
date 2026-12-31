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
.Lresident:
    /* Keep the manager process resident after finite restart policies terminate. */
    movl $0x1F0, %eax
    syscall
    jmp .Lresident

.section .note.GNU-stack,"",@progbits
