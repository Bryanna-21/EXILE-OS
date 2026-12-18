/* Minimal ring-3 PID 1 fixture: create a listener, register "init", then exit. */
.section .text
.global _start
.type _start, @function
_start:
    /* Spawn a separately loaded ELF module, then collect its direct-child exit status. */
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
    movl %eax, -40(%rsp)
    movl -40(%rsp), %edi
    leaq -48(%rsp), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FA, %eax
    syscall
    testq %rax, %rax
    jne .Lfail
    cmpq $7, -48(%rsp)
    jne .Lfail

    /* Create a channel pair; the first endpoint is the service listener. */
    leaq -32(%rsp), %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x100, %eax
    syscall
    testq %rax, %rax
    jnz .Lfail

    /* Register the listener using the boot-minted authority at [rsp-4]. */
    movl -4(%rsp), %edi
    movl -32(%rsp), %esi
    leaq .Lservice_name(%rip), %rdx
    movl $4, %r10d
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x108, %eax
    syscall
    testq %rax, %rax
    jnz .Lfail

    /* PID 1 blocks in a real receive until the kernel delivers shutdown cancellation. */
    leaq -2048(%rsp), %rax
    movq %rax, -112(%rsp)
    movl $992, -104(%rsp)
    movl $0, -100(%rsp)
    leaq -1056(%rsp), %rax
    movq %rax, -96(%rsp)
    movq $-1, -88(%rsp)
    movl -8(%rsp), %eax
    movl %eax, -80(%rsp)
    movl $0, -76(%rsp)
    movq $0, -72(%rsp)
    movl -28(%rsp), %edi
    leaq -112(%rsp), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    cmpq $-9, %rax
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
.Lservice_name:
    .ascii "init"
.Lchild_name:
    .ascii "omni-child"
