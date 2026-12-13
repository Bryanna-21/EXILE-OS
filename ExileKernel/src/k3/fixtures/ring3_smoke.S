BITS 64
SECTION .text
GLOBAL _start

_start:
    ; First syscall must return PID 42. User code validates that return value.
    mov rax, 3
    syscall
    cmp rax, 42
    jne .failed

    ; Reaching this second syscall proves execution resumed in ring 3 after SYSRET.
    mov rax, 1
    mov rdi, 0x4B335F5245545552
    syscall

.failed:
    ud2
