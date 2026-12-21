BITS 64
SECTION .text
GLOBAL _start

_start:
    ; Both processes write to the same user VA, backed by distinct physical pages.
    mov rbx, 0x00600000
    mov [rbx], rdi
    cmp rdi, 0xA
    je .process_a
    cmp rdi, 0xB
    je .process_b
    cmp rdi, 0xC
    je .process_c
    jmp .failed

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

    ; The additive explicit-handle syscall must reject SEND through a RECV-only handle.
    mov r10, [rbx + 8]
    mov rax, 7
    mov rdi, 0x00601000
    mov rsi, 9
    mov rdx, 0xCAFE
    syscall
    cmp rax, -1
    jne .failed

    ; Receive B's CANCEL-only endpoint capability before sleeping.
    mov rax, 10
    syscall
    test rax, rax
    jz .failed
    mov [rbx + 16], rax

    ; Let B's five-tick receive deadline expire through the real timer interrupt.
    mov rax, 2
    mov rdi, 10
    syscall
    test rax, rax
    jne .failed

    ; A RECV-only handle cannot cancel; the transferred CANCEL-only handle can.
    mov rdi, [rbx + 8]
    mov rax, 11
    syscall
    cmp rax, -1
    jne .failed
    mov rdi, [rbx + 16]
    mov rax, 11
    syscall
    test rax, rax
    jne .failed

    ; Close the transferred CANCEL capability, then prove the stale handle is rejected.
    mov rdi, [rbx + 16]
    mov rax, 12
    syscall
    test rax, rax
    jne .failed
    mov rdi, [rbx + 16]
    mov rax, 11
    syscall
    cmp rax, -9
    jne .failed

    ; Legacy IpcSend ignores R10 and keeps its original default-endpoint behavior.
    mov r10, 0xDEADBEEF

    ; Send the read-only message page to B through the process-owned D6 endpoint.
    mov rax, 5
    mov rdi, 0x00601000
    mov rsi, 9
    mov rdx, 0xCAFE
    syscall
    cmp rax, 9
    jne .failed

    ; A blocks in the handoff; the independent ring-3 EchoService replies before its
    ; deliberate #UD. The response remains queued while A is blocked, then is received here.
    mov rax, 1
    mov rdi, 0x4B335F50524F4341
    syscall

    mov rax, 6
    mov rdi, 0x00602000
    mov rsi, 64
    syscall
    cmp rax, 14
    jne .failed
    mov rbx, 0x00602000
    cmp dword [rbx], 0x6f686365
    jne .failed
    cmp byte [rbx + 4], ':'
    jne .failed
    cmp dword [rbx + 5], 0x636f7270
    jne .failed
    cmp dword [rbx + 9], 0x2d737365
    jne .failed
    cmp byte [rbx + 13], 'A'
    jne .failed

    mov rax, 0
    xor rdi, rdi
    syscall
    jmp .failed

.process_b:
    ; Invalid copy-out must fail before the receive can consume the queued message.
    mov rax, 6
    mov rdi, 0x0000800000000000
    mov rsi, 64
    syscall
    cmp rax, -14
    jne .failed

    ; Send B's CANCEL-only capability to A over the reverse direction of the pair.
    mov rax, 9
    syscall
    cmp rax, 1
    jne .failed

    ; A timed receive blocks first. The kernel timer must expire it before A's later send.
    mov rax, 8
    mov rdi, 0x00602000
    mov rsi, 64
    mov r10, 5
    syscall
    cmp rax, -110
    jne .failed

    ; A cancels this first ordinary receive after B's five-tick timeout.
    mov rax, 6
    mov rdi, 0x00602000
    mov rsi, 64
    syscall
    cmp rax, -125
    jne .failed

    ; B blocks again; A's following send wakes this second receive.
    mov rax, 6
    mov rdi, 0x00602000
    mov rsi, 64
    syscall
    cmp rax, 9
    jne .failed
    cmp rdx, 0xCAFE
    jne .failed
    mov rbx, 0x00602000
    cmp dword [rbx], 0x636F7270
    jne .failed
    cmp dword [rbx + 4], 0x2D737365
    jne .failed
    cmp byte [rbx + 8], 0x41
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

    ; EchoService constructs and sends a Response over its D6-connected endpoint.
    mov rbx, 0x00602000
    mov rcx, 9
.echo_shift:
    mov al, [rbx + rcx - 1]
    mov [rbx + rcx + 4], al
    dec rcx
    jnz .echo_shift
    mov dword [rbx], 0x6f686365
    mov byte [rbx + 4], ':'
    mov rax, 5
    mov rdi, 0x00602000
    mov rsi, 14
    mov rdx, 0xECA0
    syscall
    cmp rax, 14
    jne .failed

    ; A deliberate ring-3 #UD tests service crash detection and process-local containment.
    ud2


.process_c:
    ; The AP-only process exercises its CPU-qualified D5 owner and per-CPU SYSCALL stack.
    ; It deliberately avoids D6 IPC, whose current wait-queue fixture remains BSP-owned.
    mov rax, 3
    syscall
    cmp rax, 3
    jne .failed
    mov rax, 4
    mov rdi, 0x00601000
    mov rsi, 14
    syscall
    cmp rax, 14
    jne .failed
    mov rax, 0
    xor rdi, rdi
    syscall
    jmp .failed

.failed:
    ud2
