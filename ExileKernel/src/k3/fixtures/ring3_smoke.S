BITS 64
SECTION .text
GLOBAL _start
_start:
    mov rax, 3
    syscall
    cmp rax, 42
    jne .failed

    mov rax, 4
    lea rdi, [rel user_message]
    mov rsi, user_message_end - user_message
    syscall
    cmp rax, user_message_end - user_message
    jne .failed

    mov rax, 1
    syscall
    test rax, rax
    jne .failed

    mov rax, 3
    syscall
    cmp rax, 42
    jne .failed
    mov rax, 1
    syscall

.failed:
    ud2

SECTION .rodata
user_message: db "K3 usercopy syscall ok", 10
user_message_end:
