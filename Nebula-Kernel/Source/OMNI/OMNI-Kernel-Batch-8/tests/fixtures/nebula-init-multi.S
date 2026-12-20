/* PID 1 expects the provider failure to be contained by dependent-first shutdown. */
.section .text
.global _start
.type _start, @function
_start:
    leaq .Lservice_manager(%rip), %rdi
    movl $12, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    cmpq $1, %rax
    jne .Lfail

    movl $42, %edi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1F1, %eax
    syscall

.Lfail:
    movl $-1, %edi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1F1, %eax
    syscall
1:
    pause
    jmp 1b

.section .rodata
.Lservice_manager:
    .ascii "omni-service"
