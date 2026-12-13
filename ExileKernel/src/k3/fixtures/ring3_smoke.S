BITS 64
SECTION .text
GLOBAL _start

_start:
    ; Both processes write to the same user VA, backed by distinct physical pages.
    mov rbx, 0x00600000
    mov [rbx], rdi
    cmp rdi, 0xA
    jne .process_b

.process_a:
    mov rax, 3
    syscall
    cmp rax, 42
    jne .failed
    mov rax, 0xFFFFFFFF
    syscall
    cmp rax, -38
    jne .failed
    mov rax, 4
    mov rdi, 0x00601000
    mov rsi, 9
    syscall
    cmp rax, 9
    jne .failed

    mov rax, 4
    mov rdi, 0x0000800000000000
    mov rsi, 1
    syscall
    cmp rax, -14
    jne .failed

    mov rax, 1
    mov rdi, 0x4B335F50524F4341
    syscall
    jmp .failed

.process_b:
    cmp rdi, 0xB
    jne .failed
    mov rax, 3
    syscall
    cmp rax, 84
    jne .failed
    mov rax, 0xFFFFFFFF
    syscall
    cmp rax, -38
    jne .failed
    mov rax, 4
    mov rdi, 0x00601000
    mov rsi, 9
    syscall
    cmp rax, 9
    jne .failed

    mov rax, 4
    mov rdi, 0x0000800000000000
    mov rsi, 1
    syscall
    cmp rax, -14
    jne .failed

    mov rax, 1
    mov rdi, 0x4B335F50524F4342
    syscall

.failed:
    ud2
