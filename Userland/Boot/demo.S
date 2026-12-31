/* Native child process used by the bootable shell spawn/wait integration test. */
.section .text
.global _start
.type _start, @function
_start:
    leaq .Lmessage(%rip), %rdi
    movl $.Lmessage_len, %esi
    movl $0x200, %eax
    syscall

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

.section .rodata
.Lmessage: .ascii "Nebula demo child: hello from a separate process\r\n"
.set .Lmessage_len, . - .Lmessage
