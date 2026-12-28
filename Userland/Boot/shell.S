/* Minimal interactive native shell used directly as PID 1 for the first bootable slice. */
.section .text
.global _start
.type _start, @function
_start:
    xorq %r12, %r12
    leaq .Lbanner(%rip), %rdi
    movl $.Lbanner_len, %esi
    call .Lwrite
.Lprompt:
    leaq .Lprompt_text(%rip), %rdi
    movl $.Lprompt_len, %esi
    call .Lwrite
.Lread:
    leaq .Linput(%rip), %rdi
    movl $64, %esi
    movl $0x201, %eax
    syscall
    cmpq $-11, %rax
    je .Lyield
    testq %rax, %rax
    jle .Lyield
    movq %rax, %r13
    xorq %r14, %r14
.Lconsume:
    cmpq %r13, %r14
    jae .Lread
    movzbl .Linput(,%r14,1), %eax
    incq %r14
    cmpb $13, %al
    je .Lconsume
    cmpb $10, %al
    je .Lcommand
    cmpb $8, %al
    je .Lbackspace
    cmpq $120, %r12
    jae .Lconsume
    movb %al, .Lline(%r12)
    incq %r12
    movb %al, .Lchar
    leaq .Lchar(%rip), %rdi
    movl $1, %esi
    call .Lwrite
    jmp .Lconsume
.Lbackspace:
    testq %r12, %r12
    jz .Lconsume
    decq %r12
    leaq .Lerase(%rip), %rdi
    movl $3, %esi
    call .Lwrite
    jmp .Lconsume
.Lcommand:
    leaq .Lnewline(%rip), %rdi
    movl $2, %esi
    call .Lwrite
    cmpq $4, %r12
    jne .Lcheck_version
    cmpb $'h', .Lline
    jne .Lunknown
    cmpb $'e', .Lline+1
    jne .Lunknown
    cmpb $'l', .Lline+2
    jne .Lunknown
    cmpb $'p', .Lline+3
    jne .Lunknown
    leaq .Lhelp(%rip), %rdi
    movl $.Lhelp_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_version:
    cmpq $7, %r12
    jne .Lcheck_clear
    cmpb $'v', .Lline
    jne .Lunknown
    cmpb $'e', .Lline+1
    jne .Lunknown
    cmpb $'r', .Lline+2
    jne .Lunknown
    cmpb $'s', .Lline+3
    jne .Lunknown
    cmpb $'i', .Lline+4
    jne .Lunknown
    cmpb $'o', .Lline+5
    jne .Lunknown
    cmpb $'n', .Lline+6
    jne .Lunknown
    leaq .Lversion(%rip), %rdi
    movl $.Lversion_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_clear:
    cmpq $5, %r12
    jne .Lunknown
    cmpb $'c', .Lline
    jne .Lunknown
    cmpb $'l', .Lline+1
    jne .Lunknown
    cmpb $'e', .Lline+2
    jne .Lunknown
    cmpb $'a', .Lline+3
    jne .Lunknown
    cmpb $'r', .Lline+4
    jne .Lunknown
    leaq .Lclear(%rip), %rdi
    movl $.Lclear_len, %esi
    call .Lwrite
    jmp .Lreset
.Lunknown:
    leaq .Lunknown_text(%rip), %rdi
    movl $.Lunknown_len, %esi
    call .Lwrite
.Lreset:
    xorq %r12, %r12
    jmp .Lprompt
.Lyield:
    movl $0x1F0, %eax
    syscall
    jmp .Lread

.Lwrite:
    movl $0x200, %eax
    syscall
    ret

.section .rodata
.Lbanner: .ascii "Nebula OS shell (native user process)\r\nType help for commands.\r\n"
.set .Lbanner_len, . - .Lbanner
.Lprompt_text: .ascii "nebula> "
.set .Lprompt_len, . - .Lprompt_text
.Lhelp: .ascii "Commands: help, version, clear\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"
.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
