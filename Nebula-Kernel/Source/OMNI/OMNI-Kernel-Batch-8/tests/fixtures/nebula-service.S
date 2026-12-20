/* Canonical Nebula service fixture: report one heartbeat, then stop reporting. */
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
1:
    pause
    jmp 1b
.Lfail:
    ud2
