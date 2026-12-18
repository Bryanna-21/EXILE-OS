/* Independently loaded ring-3 child: exit with a distinctive status for PID 1 wait. */
.section .text
.global _start
.type _start, @function
_start:
    movl $7, %edi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1F1, %eax
    syscall
.Lunexpected_return:
    ud2
    jmp .Lunexpected_return
