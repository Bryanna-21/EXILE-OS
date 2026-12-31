/* Native child used to prove process entry, argv/envp and wait status. */
.section .text
.global _start
.type _start, @function
_start:
    movq (%rsp), %rax
    testq %rax, %rax
    je .Lprint_message
    cmpq $3, %rax
    jne .Lbad_arguments

    movq 8(%rsp), %rsi
    leaq .Lexpected_path(%rip), %rdi
    call .Lstrcmp
    testl %eax, %eax
    jne .Lbad_arguments

    movq 16(%rsp), %rsi
    leaq .Lexpected_argument(%rip), %rdi
    call .Lstrcmp
    testl %eax, %eax
    jne .Lbad_arguments

    movq 24(%rsp), %rsi
    leaq .Lexpected_argument_two(%rip), %rdi
    call .Lstrcmp
    testl %eax, %eax
    jne .Lbad_arguments

    movq 40(%rsp), %rsi
    leaq .Lexpected_env(%rip), %rdi
    call .Lstrcmp
    testl %eax, %eax
    jne .Lbad_arguments

    movq 48(%rsp), %rsi
    leaq .Lexpected_env_two(%rip), %rdi
    call .Lstrcmp
    testl %eax, %eax
    jne .Lbad_arguments

    leaq .Largs_ok(%rip), %rdi
    movl $.Largs_ok_len, %esi
    movl $0x200, %eax
    syscall
    jmp .Lprint_message

.Lbad_arguments:
    leaq .Largs_bad(%rip), %rdi
    movl $.Largs_bad_len, %esi
    movl $0x200, %eax
    syscall
    movl $8, %edi
    jmp .Lexit

.Lprint_message:
    leaq .Lmessage(%rip), %rdi
    movl $.Lmessage_len, %esi
    movl $0x200, %eax
    syscall
    movl $7, %edi

.Lexit:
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

.Lstrcmp:
.Lstrcmp_loop:
    movzbl (%rdi), %eax
    movzbl (%rsi), %ecx
    cmpl %ecx, %eax
    jne .Lstrcmp_bad
    testl %eax, %eax
    je .Lstrcmp_good
    incq %rdi
    incq %rsi
    jmp .Lstrcmp_loop
.Lstrcmp_bad:
    movl $1, %eax
    ret
.Lstrcmp_good:
    xorl %eax, %eax
    ret

.section .rodata
.Lexpected_path: .asciz "/bin/DEMO.ELF"
.Lexpected_argument: .asciz "hello"
.Lexpected_argument_two: .asciz "world"
.Lexpected_env: .asciz "NEBULA_OS=EXILE"
.Lexpected_env_two: .asciz "PATH=/bin"
.Largs_ok: .ascii "Nebula argv/envp validated\r\n"
.set .Largs_ok_len, . - .Largs_ok
.Largs_bad: .ascii "Nebula argv/envp validation failed\r\n"
.set .Largs_bad_len, . - .Largs_bad
.Lmessage: .ascii "Nebula demo child: hello from a separate process\r\n"
.set .Lmessage_len, . - .Lmessage
