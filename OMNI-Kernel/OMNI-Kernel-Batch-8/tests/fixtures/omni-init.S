/* Minimal ring-3 PID 1 fixture: create a listener, register "init", then exit. */
.section .text
.global _start
.type _start, @function
_start:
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
