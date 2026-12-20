/* Nebula canonical process test: spawn a module, wait transactionally, then exit 42. */
.section .text
.global _start
.type _start, @function
_start:
    leaq .Lchild_name(%rip), %rdi
    movl $10, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1F9, %eax
    syscall
    testq %rax, %rax
    jle .Lfail
    movl %eax, -8(%rsp)

    movl -8(%rsp), %edi
    leaq -16(%rsp), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FA, %eax
    syscall
    testq %rax, %rax
    jne .Lfail
    cmpq $7, -16(%rsp)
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
.Lchild_name:
    .ascii "omni-child"
