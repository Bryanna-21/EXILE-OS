/* Native service fixture: heartbeat once, then fail to exercise bounded restart policy. */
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
    jne .Lheartbeat_rejected
    leaq .Lservice_ready(%rip), %rdi
    movl $.Lservice_ready_len, %esi
    movl $0x200, %eax
    syscall
    movl $7, %edi
    jmp .Lexit
.Lheartbeat_rejected:
    movl $9, %edi
.Lexit:
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1F1, %eax
    syscall
    ud2
.section .rodata
.Lservice_ready: .ascii "Nebula service: filesystem manifest launch and heartbeat ok\\r\\n"
.set .Lservice_ready_len, . - .Lservice_ready

.section .note.GNU-stack,"",@progbits
