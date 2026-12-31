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
    cmpq $4096, %r12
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
    jne .Lcheck_ls
    cmpb $'c', .Lline
    jne .Lcheck_ls
    cmpb $'l', .Lline+1
    jne .Lcheck_ls
    cmpb $'e', .Lline+2
    jne .Lcheck_ls
    cmpb $'a', .Lline+3
    jne .Lcheck_ls
    cmpb $'r', .Lline+4
    jne .Lcheck_ls
    leaq .Lclear(%rip), %rdi
    movl $.Lclear_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_ls:
    cmpq $2, %r12
    je .Llist_root
    cmpq $4, %r12
    jb .Lcheck_save
    cmpb $'l', .Lline
    jne .Lcheck_save
    cmpb $'s', .Lline+1
    jne .Lcheck_save
    cmpb $' ', .Lline+2
    jne .Lcheck_save
    leaq .Lline+3(%rip), %rdi
    movq %r12, %rsi
    subq $3, %rsi
    jmp .Llist_call
.Llist_root:
    leaq .Lline(%rip), %rdi
    xorq %rsi, %rsi
.Llist_call:
    leaq .Lfile_buffer(%rip), %rdx
    movl $4096, %r10d
    movl $0x1FE, %eax
    syscall
    testq %rax, %rax
    js .Llist_error
    movq %rax, %rsi
    leaq .Lfile_buffer(%rip), %rdi
    call .Lwrite
    jmp .Lreset
.Llist_error:
    leaq .Llist_error_text(%rip), %rdi
    movl $.Llist_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_save:
    cmpq $6, %r12
    jb .Lcat_check
    cmpb $'s', .Lline
    jne .Lcat_check
    cmpb $'a', .Lline+1
    jne .Lcat_check
    cmpb $'v', .Lline+2
    jne .Lcat_check
    cmpb $'e', .Lline+3
    jne .Lcat_check
    cmpb $' ', .Lline+4
    jne .Lcat_check
    leaq .Lpersist_path(%rip), %rdi
    movl $15, %esi
    leaq .Lline+5(%rip), %rdx
    movq %r12, %r10
    subq $5, %r10
    movl $0x1FF, %eax
    syscall
    testq %rax, %rax
    jle .Lsave_error
    leaq .Lsave_ok(%rip), %rdi
    movl $.Lsave_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lsave_error:
    leaq .Lsave_error_text(%rip), %rdi
    movl $.Lsave_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcat_check:
    cmpq $5, %r12
    jb .Lcheck_run
    cmpb $99, .Lline
    jne .Lcheck_run
    cmpb $97, .Lline+1
    jne .Lcheck_run
    cmpb $116, .Lline+2
    jne .Lcheck_run
    cmpb $32, .Lline+3
    jne .Lcheck_run
    leaq .Lline+4(%rip), %rdi
    movq %r12, %rsi
    subq $4, %rsi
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
.Lcheck_run:
    cmpq $5, %r12
    jb .Lcheck_service
    cmpb $114, .Lline
    jne .Lcheck_exec
    cmpb $117, .Lline+1
    jne .Lcheck_exec
    cmpb $110, .Lline+2
    jne .Lcheck_exec
    cmpb $32, .Lline+3
    jne .Lcheck_service
    leaq .Lline+4(%rip), %rdi
    movq %r12, %rsi
    subq $4, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1F9, %eax
    syscall
    testq %rax, %rax
    jle .Lrun_error
    movq %rax, .Lchild_pid(%rip)
    movq %rax, %rdi
    leaq .Lchild_status(%rip), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FA, %eax
    syscall
    testq %rax, %rax
    js .Lrun_error
    leaq .Lrun_ok(%rip), %rdi
    movl $.Lrun_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lrun_error:
    leaq .Lrun_error_text(%rip), %rdi
    movl $.Lrun_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exec:
    cmpq $6, %r12
    jb .Lcheck_service
    cmpb $101, .Lline
    jne .Lcheck_service
    cmpb $120, .Lline+1
    jne .Lcheck_service
    cmpb $101, .Lline+2
    jne .Lcheck_service
    cmpb $99, .Lline+3
    jne .Lcheck_service
    cmpb $32, .Lline+4
    jne .Lcheck_service
    leaq .Lline+5(%rip), %rdi
    movq %r12, %rsi
    subq $5, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %rcx, %rcx
.Lexec_find_separator:
    cmpq %rsi, %rcx
    jae .Lexec_no_arguments
    cmpb $32, (%rdi,%rcx)
    je .Lexec_arguments
    incq %rcx
    jmp .Lexec_find_separator
.Lexec_arguments:
    testq %rcx, %rcx
    jz .Lrun_error
    movq %rcx, %r11
    leaq 1(%rdi,%rcx), %rdx
    movq %rsi, %r10
    subq %rcx, %r10
    movb $0, (%rdi,%rcx)
    movq %r11, %rsi
    leaq .Lline(%rip), %rax
    movb $0, (%rax,%r12)
    xorq %rcx, %rcx
.Lexec_pack_arguments:
    leaq -1(%r10), %r11
    cmpq %r11, %rcx
    jae .Lexec_ready
    cmpb $32, (%rdx,%rcx)
    jne .Lexec_pack_next
    movb $0, (%rdx,%rcx)
.Lexec_pack_next:
    incq %rcx
    jmp .Lexec_pack_arguments
.Lexec_no_arguments:
    leaq .Lline(%rip), %rax
    movb $0, (%rax,%r12)
.Lexec_ready:
    leaq .Ldefault_env(%rip), %r8
    movl $.Ldefault_env_len, %r9d
    movl $0x1F8, %eax
    syscall
    testq %rax, %rax
    jle .Lrun_error
    movq %rax, .Lchild_pid(%rip)
    movq %rax, %rdi
    leaq .Lchild_status(%rip), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FA, %eax
    syscall
    testq %rax, %rax
    js .Lrun_error
    leaq .Lrun_ok(%rip), %rdi
    movl $.Lrun_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_service:
    cmpq $7, %r12
    jne .Lcheck_exit
    cmpb $115, .Lline
    jne .Lcheck_exit
    cmpb $101, .Lline+1
    jne .Lcheck_exit
    cmpb $114, .Lline+2
    jne .Lcheck_exit
    cmpb $118, .Lline+3
    jne .Lcheck_exit
    cmpb $105, .Lline+4
    jne .Lcheck_exit
    cmpb $99, .Lline+5
    jne .Lcheck_exit
    cmpb $101, .Lline+6
    jne .Lcheck_exit
    leaq .Lservice_name(%rip), %rdi
    movl $.Lservice_name_len, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    testq %rax, %rax
    js .Lservice_error
    leaq .Lservice_ok(%rip), %rdi
    movl $.Lservice_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lservice_error:
    leaq .Lservice_error_text(%rip), %rdi
    movl $.Lservice_error_len, %esi
    call .Lwrite
    jmp .Lreset
.Lcheck_exit:
    cmpq $4, %r12
    jne .Lunknown
    cmpb $101, .Lline
    jne .Lunknown
    cmpb $120, .Lline+1
    jne .Lunknown
    cmpb $105, .Lline+2
    jne .Lunknown
    cmpb $116, .Lline+3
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], service, save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lservice_name: .ascii "omni-service"
.set .Lservice_name_len, . - .Lservice_name
.Lservice_ok: .ascii "service supervisor completed\r\n"
.set .Lservice_ok_len, . - .Lservice_ok
.Lservice_error_text: .ascii "service: supervisor failed\r\n"
.set .Lservice_error_len, . - .Lservice_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
s', .Lline
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+1
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
r', .Lline+2
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
v', .Lline+3
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
i', .Lline+4
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
c', .Lline+5
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+6
    jne .Lcheck_exit
    leaq .Lservice_name(%rip), %rdi
    movl $.Lservice_name_len, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    testq %rax, %rax
    js .Lservice_error
    leaq .Lservice_ok(%rip), %rdi
    movl $.Lservice_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lservice_error:
    leaq .Lservice_error_text(%rip), %rdi
    movl $.Lservice_error_len, %esi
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
s', .Lline
    jne .Lcheck_exit
    cmpb 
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], service, save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lservice_name: .ascii "omni-service"
.set .Lservice_name_len, . - .Lservice_name
.Lservice_ok: .ascii "service supervisor completed\r\n"
.set .Lservice_ok_len, . - .Lservice_ok
.Lservice_error_text: .ascii "service: supervisor failed\r\n"
.set .Lservice_error_len, . - .Lservice_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
s', .Lline
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+1
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
r', .Lline+2
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
v', .Lline+3
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
i', .Lline+4
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
c', .Lline+5
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+6
    jne .Lcheck_exit
    leaq .Lservice_name(%rip), %rdi
    movl $.Lservice_name_len, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    testq %rax, %rax
    js .Lservice_error
    leaq .Lservice_ok(%rip), %rdi
    movl $.Lservice_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lservice_error:
    leaq .Lservice_error_text(%rip), %rdi
    movl $.Lservice_error_len, %esi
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+1
    jne .Lcheck_exit
    cmpb 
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], service, save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lservice_name: .ascii "omni-service"
.set .Lservice_name_len, . - .Lservice_name
.Lservice_ok: .ascii "service supervisor completed\r\n"
.set .Lservice_ok_len, . - .Lservice_ok
.Lservice_error_text: .ascii "service: supervisor failed\r\n"
.set .Lservice_error_len, . - .Lservice_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
s', .Lline
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+1
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
r', .Lline+2
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
v', .Lline+3
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
i', .Lline+4
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
c', .Lline+5
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+6
    jne .Lcheck_exit
    leaq .Lservice_name(%rip), %rdi
    movl $.Lservice_name_len, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    testq %rax, %rax
    js .Lservice_error
    leaq .Lservice_ok(%rip), %rdi
    movl $.Lservice_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lservice_error:
    leaq .Lservice_error_text(%rip), %rdi
    movl $.Lservice_error_len, %esi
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
r', .Lline+2
    jne .Lcheck_exit
    cmpb 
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], service, save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lservice_name: .ascii "omni-service"
.set .Lservice_name_len, . - .Lservice_name
.Lservice_ok: .ascii "service supervisor completed\r\n"
.set .Lservice_ok_len, . - .Lservice_ok
.Lservice_error_text: .ascii "service: supervisor failed\r\n"
.set .Lservice_error_len, . - .Lservice_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
s', .Lline
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+1
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
r', .Lline+2
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
v', .Lline+3
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
i', .Lline+4
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
c', .Lline+5
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+6
    jne .Lcheck_exit
    leaq .Lservice_name(%rip), %rdi
    movl $.Lservice_name_len, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    testq %rax, %rax
    js .Lservice_error
    leaq .Lservice_ok(%rip), %rdi
    movl $.Lservice_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lservice_error:
    leaq .Lservice_error_text(%rip), %rdi
    movl $.Lservice_error_len, %esi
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
v', .Lline+3
    jne .Lcheck_exit
    cmpb 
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], service, save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lservice_name: .ascii "omni-service"
.set .Lservice_name_len, . - .Lservice_name
.Lservice_ok: .ascii "service supervisor completed\r\n"
.set .Lservice_ok_len, . - .Lservice_ok
.Lservice_error_text: .ascii "service: supervisor failed\r\n"
.set .Lservice_error_len, . - .Lservice_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
s', .Lline
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+1
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
r', .Lline+2
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
v', .Lline+3
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
i', .Lline+4
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
c', .Lline+5
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+6
    jne .Lcheck_exit
    leaq .Lservice_name(%rip), %rdi
    movl $.Lservice_name_len, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    testq %rax, %rax
    js .Lservice_error
    leaq .Lservice_ok(%rip), %rdi
    movl $.Lservice_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lservice_error:
    leaq .Lservice_error_text(%rip), %rdi
    movl $.Lservice_error_len, %esi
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
i', .Lline+4
    jne .Lcheck_exit
    cmpb 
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], service, save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lservice_name: .ascii "omni-service"
.set .Lservice_name_len, . - .Lservice_name
.Lservice_ok: .ascii "service supervisor completed\r\n"
.set .Lservice_ok_len, . - .Lservice_ok
.Lservice_error_text: .ascii "service: supervisor failed\r\n"
.set .Lservice_error_len, . - .Lservice_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
s', .Lline
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+1
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
r', .Lline+2
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
v', .Lline+3
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
i', .Lline+4
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
c', .Lline+5
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+6
    jne .Lcheck_exit
    leaq .Lservice_name(%rip), %rdi
    movl $.Lservice_name_len, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    testq %rax, %rax
    js .Lservice_error
    leaq .Lservice_ok(%rip), %rdi
    movl $.Lservice_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lservice_error:
    leaq .Lservice_error_text(%rip), %rdi
    movl $.Lservice_error_len, %esi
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
c', .Lline+5
    jne .Lcheck_exit
    cmpb 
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], service, save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lservice_name: .ascii "omni-service"
.set .Lservice_name_len, . - .Lservice_name
.Lservice_ok: .ascii "service supervisor completed\r\n"
.set .Lservice_ok_len, . - .Lservice_ok
.Lservice_error_text: .ascii "service: supervisor failed\r\n"
.set .Lservice_error_len, . - .Lservice_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
s', .Lline
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+1
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
r', .Lline+2
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
v', .Lline+3
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
i', .Lline+4
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
c', .Lline+5
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+6
    jne .Lcheck_exit
    leaq .Lservice_name(%rip), %rdi
    movl $.Lservice_name_len, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    testq %rax, %rax
    js .Lservice_error
    leaq .Lservice_ok(%rip), %rdi
    movl $.Lservice_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lservice_error:
    leaq .Lservice_error_text(%rip), %rdi
    movl $.Lservice_error_len, %esi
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+6
    jne .Lcheck_exit
    leaq .Lservice_name(%rip), %rdi
    movl $.Lservice_name_len, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    testq %rax, %rax
    js .Lservice_error
    leaq .Lservice_ok(%rip), %rdi
    movl $.Lservice_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lservice_error:
    leaq .Lservice_error_text(%rip), %rdi
    movl $.Lservice_error_len, %esi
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], service, save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lservice_name: .ascii "omni-service"
.set .Lservice_name_len, . - .Lservice_name
.Lservice_ok: .ascii "service supervisor completed\r\n"
.set .Lservice_ok_len, . - .Lservice_ok
.Lservice_error_text: .ascii "service: supervisor failed\r\n"
.set .Lservice_error_len, . - .Lservice_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
s', .Lline
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+1
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
r', .Lline+2
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
v', .Lline+3
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
i', .Lline+4
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
c', .Lline+5
    jne .Lcheck_exit
    cmpb     cmpq $4, %r12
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
e', .Lline+6
    jne .Lcheck_exit
    leaq .Lservice_name(%rip), %rdi
    movl $.Lservice_name_len, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1FB, %eax
    syscall
    testq %rax, %rax
    js .Lservice_error
    leaq .Lservice_ok(%rip), %rdi
    movl $.Lservice_ok_len, %esi
    call .Lwrite
    jmp .Lreset
.Lservice_error:
    leaq .Lservice_error_text(%rip), %rdi
    movl $.Lservice_error_len, %esi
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
.Lhelp: .ascii "Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], save TEXT, exit\r\n"
.set .Lhelp_len, . - .Lhelp
.Lversion: .ascii "Nebula OS MVP 0.1\r\n"
.set .Lversion_len, . - .Lversion
.Lclear: .ascii "\033[2J\033[H"
.set .Lclear_len, . - .Lclear
.Lfile_error_text: .ascii "cat: unable to read requested path\r\n"
.set .Lfile_error_len, . - .Lfile_error_text
.Llist_error_text: .ascii "ls: unable to list directory\r\n"
.set .Llist_error_len, . - .Llist_error_text
.Lpersist_path: .ascii "/var/NEBULA.TXT"
.Ldefault_env: .asciz "NEBULA_OS=EXILE"
    .asciz "PATH=/bin"
.set .Ldefault_env_len, . - .Ldefault_env
.Lrun_ok: .ascii "process completed\r\n"
.set .Lrun_ok_len, . - .Lrun_ok
.Lrun_error_text: .ascii "run: module launch or wait failed\r\n"
.set .Lrun_error_len, . - .Lrun_error_text
.Lsave_ok: .ascii "saved to /var/NEBULA.TXT\r\n"
.set .Lsave_ok_len, . - .Lsave_ok
.Lsave_error_text: .ascii "save: write failed (maximum 4 KiB)\r\n"
.set .Lsave_error_len, . - .Lsave_error_text
.Lunknown_text: .ascii "Unknown command. Type help.\r\n"
.set .Lunknown_len, . - .Lunknown_text
.Lnewline: .ascii "\r\n"
.Lerase: .ascii "\b \b"

.section .bss
.align 16
.Linput: .skip 64
.Lline: .skip 4096
.Lchar: .skip 1
.align 16
.Lfile_buffer: .skip 4096
.align 8
.Lchild_pid: .quad 0
.Lchild_status: .quad 0
