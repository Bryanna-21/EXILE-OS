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
    cmp rax, 1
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

    ; Send a real D6 request and move one process-owned capability to B.
    mov rax, 5
    mov rdi, 0x00601000
    mov rsi, 9
    syscall
    test rax, rax
    jne .failed

    ; Process B may fault; the K3 handler resumes this saved continuation.
    mov rax, 0
    xor rdi, rdi
    syscall
    jmp .failed

.process_b:
    cmp rdi, 0xB
    jne .failed
    mov rax, 3
    syscall
    cmp rax, 2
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

    ; Invalid copy-out pointers must be rejected before the queued message is consumed.
    mov rax, 6
    mov rdi, 0x0000800000000000
    mov rsi, 128
    syscall
    cmp rax, -14
    jne .failed

    ; Receive the request and verify the kernel copied it into this process.
    mov rax, 6
    mov rdi, 0x00600080
    mov rsi, 128
    syscall
    cmp rax, 9
    jne .failed
    mov rbx, [rdi]
    cmp rbx, 0x2D737365636F7270
    jne .failed
    cmp byte [rdi + 8], 0x41
    jne .failed

    ; A user #UD must terminate only this process and resume process A.
    ud2

.failed:
    ud2
