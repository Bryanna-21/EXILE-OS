/* Service fixture: heartbeat, poll authenticated stop control, clean up, acknowledge, exit. */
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
    movl $0x1FC, %eax
    syscall
    testq %rax, %rax
    jne .Lfail

.Lpoll:
    xorq %rdi, %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FD, %eax
    syscall
    cmpq $1, %rax
    je .Lstop
    testq %rax, %rax
    jne .Lfail
    pause
    jmp .Lpoll

.Lstop:
    /* Cleanup is complete; acknowledge only after the stop request was observed. */
    xorq %rdi, %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FE, %eax
    syscall
    testq %rax, %rax
    jne .Lfail

    xorq %rdi, %rdi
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
