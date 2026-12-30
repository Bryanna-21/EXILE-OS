/* Native PID 1: interactive serial shell with read-only rootfs file access. */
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
    jne .Lcheck_exit
    cmpb $'e', .Lline+1
    jne .Lcheck_exit
    cmpb $'l', .Lline+2
    jne .Lcheck_exit
    cmpb $'p', .Lline+3
    jne .Lcheck_exit
    leaq .Lhelp(%rip), %rdi
    movl $.Lhelp_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_version:
    cmpq $7, %r12
    jne .Lcheck_clear
    cmpb $'v', .Lline
    jne .Lcheck_clear
    cmpb $'e', .Lline+1
    jne .Lcheck_clear
    cmpb $'r', .Lline+2
    jne .Lcheck_clear
    cmpb $'s', .Lline+3
    jne .Lcheck_clear
    cmpb $'i', .Lline+4
    jne .Lcheck_clear
    cmpb $'o', .Lline+5
    jne .Lcheck_clear
    cmpb $'n', .Lline+6
    jne .Lcheck_clear
    leaq .Lversion(%rip), %rdi
    movl $.Lversion_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_clear:
    cmpq $5, %r12
    jne .Lcheck_cat
    cmpb $'c', .Lline
    jne .Lcheck_cat
    cmpb $'l', .Lline+1
    jne .Lcheck_cat
    cmpb $'e', .Lline+2
    jne .Lcheck_cat
    cmpb $'a', .Lline+3
    jne .Lcheck_cat
    cmpb $'r', .Lline+4
    jne .Lcheck_cat
    leaq .Lclear(%rip), %rdi
    movl $.Lclear_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_cat:
    cmpq $19, %r12
    jne .Lcheck_exit
    cmpb $'c', .Lline
    jne .Lcheck_exit
    cmpb $'a', .Lline+1
    jne .Lcheck_exit
    cmpb $'t', .Lline+2
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
 ', .Lline+3
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
/', .Lline+4
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
e', .Lline+5
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
t', .Lline+6
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
c', .Lline+7
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
/', .Lline+8
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
o', .Lline+9
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
s', .Lline+10
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
-', .Lline+11
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
r', .Lline+12
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
e', .Lline+13
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
l', .Lline+14
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
e', .Lline+15
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
a', .Lline+16
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
s', .Lline+17
    jne .Lcheck_exit
    cmpb 
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
e', .Lline+18
    jne .Lcheck_exit
    leaq .Lrootfs_path(%rip), %rdi
    movl $15, %esi
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FD, %eax
    syscall
    testq %rax, %rax
    jle .Lfile_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Lfile_error:
    leaq .Lfile_error_text(%rip), %rdi
    movl $.Lfile_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $'e', .Lline
    jne .Lunknown
    cmpb $'x', .Lline+1
    jne .Lunknown
    cmpb $'i', .Lline+2
    jne .Lunknown
    cmpb $'t', .Lline+3
    jne .Lunknown
    movl $42, %edi
    movl $0x101, %eax
    syscall
    jmp .Lread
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
.Lhelp: .ascii "Commands: help, version, clear, cat /etc/os-release, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lrootfs_path: .ascii "/etc/os-release"
.Lfile_error_text: .ascii "cat: unable to read /etc/os-release\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 128
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
