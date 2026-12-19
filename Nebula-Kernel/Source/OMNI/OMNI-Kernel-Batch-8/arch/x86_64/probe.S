/* OMNI Batch 8 boot-time self-test probes and the ring-3 entry/test programs.
 *
 * Each omni8_probe_* routine records its own stack pointer and a resume address, then
 * executes ONE instruction that is expected to trap. The kernel's trap dispatcher, when it
 * has been told to expect that vector, records what it saw and rewrites the trap frame so
 * execution continues at the resume label with the stack as it was on entry. A routine
 * whose instruction does not trap simply falls through to the same `ret`.
 */
    .text
    .macro PROBE name
    .globl omni8_probe_\name
    .type omni8_probe_\name, @function
omni8_probe_\name:
    movq %rsp, omni8_probe_sp(%rip)
    leaq 1f(%rip), %rax
    movq %rax, omni8_probe_resume(%rip)
    .endm
    .macro PROBE_END name
1:  ret
    .size omni8_probe_\name, .-omni8_probe_\name
    .endm

    PROBE read          /* rdi = address */
    movq (%rdi), %rax
    PROBE_END read

    PROBE write         /* rdi = address, rsi = value */
    movq %rsi, (%rdi)
    PROBE_END write

    PROBE exec          /* rdi = address to call */
    callq *%rdi
    PROBE_END exec

    PROBE ud
    ud2
    PROBE_END ud

    PROBE bp
    int3
    PROBE_END bp

    PROBE de
    xorl %ecx, %ecx
    movl $1, %eax
    xorl %edx, %edx
    divl %ecx
    PROBE_END de

    /* Executable, readable kernel function used as the positive control for exec probes. */
    .globl omni8_probe_nop
    .type omni8_probe_nop, @function
omni8_probe_nop:
    ret
    .size omni8_probe_nop, .-omni8_probe_nop

/* void omni8_enter_user(const uint64_t frame[5]): load the iretq frame (RIP, CS, RFLAGS,
 * RSP, SS) as the stack and iretq. Never returns. */
    .globl omni8_enter_user
    .type omni8_enter_user, @function
omni8_enter_user:
    movq %rdi, %rsp
    iretq
    .size omni8_enter_user, .-omni8_enter_user

/* Ring-3 integration program, copied into the user window.
 * Exercises the real Batch 11 syscall path:
 *   create a channel pair, transfer a channel and cancellation capability, exercise
 *   blocking and cancellation-aware receive, then use the DPL-3 interrupt and exit syscall.
 * All argument and message structures live on the mapped user stack.
 */
    .section .rodata
    .globl omni8_user_blob_start
    .globl omni8_user_blob_end
omni8_user_blob_start:
    /* Identify this process through the scheduler-owned address-space id. */
    movl $0x1F4, %eax
    syscall
    subq $3584, %rsp
    movq %rsp, %r12
    movabsq $0x40010000, %r13
    cmpq $1, %rax
    je .Lipc_sender
    cmpq $2, %rax
    je .Lipc_receiver
    jmp .Lipc_fail

.Lipc_sender:
    movl $10, 3300(%r12)       /* diagnostic stage */
    /* Endpoint 0 was provisioned only in address space 1. */
    movl 0(%r13), %r14d

    /* Create a second channel pair in user space. One end stays here; the
     * other is transferred to address space 2 in the bootstrap message. */
    leaq 256(%r12), %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x100, %eax
    syscall
    testq %rax, %rax
    jnz .Lipc_fail
    movl 256(%r12), %r15d       /* retained peer endpoint */
    movl 260(%r12), %eax        /* endpoint to move to receiver */

    /* One MOVE descriptor: Channel, full default rights (0x1bb). */
    movl %eax, 320(%r12)
    movb $1, 324(%r12)          /* ObjectType::Channel */
    movb $1, 325(%r12)          /* Mode::Move */
    movl $0x1bb, 328(%r12)      /* READ|WRITE|DUPLICATE|TRANSFER|WAIT|ADMIN|INSPECT */

    /* Wire header (32 bytes) + payload "ipc" at [rsp+64]. */
    movl $35, 64(%r12)
    movw $1, 68(%r12)
    movw $1, 70(%r12)
    movw $1, 76(%r12)
    movq $0x1234, 80(%r12)
    movl $3, 88(%r12)
    movl $1, 92(%r12)           /* one capability descriptor */
    movb $0x69, 96(%r12)
    movb $0x70, 97(%r12)
    movb $0x63, 98(%r12)

    /* SEND_ARGS at [rsp+112]. */
    leaq 64(%r12), %rax
    movq %rax, 112(%r12)
    movl $35, 120(%r12)
    movl $1, 124(%r12)
    leaq 320(%r12), %rax
    movq %rax, 128(%r12)

    /* Batch 11 SYS_SEND(0x102): move the descriptor across spaces. */
    movl %r14d, %edi
    leaq 112(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x102, %eax
    syscall
    testq %rax, %rax
    jnz .Lipc_fail

    /* Create a cancellation object. Keep the SIGNAL capability here and copy a
     * WAIT|TRANSFER capability into the second message for the receiver. */
    xorq %rdi, %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $11, 3300(%r12)
    movl $0x104, %eax
    syscall
    testl %eax, %eax
    jz .Lipc_fail
    movl %eax, %ebp
    movl $12, 3300(%r12)

    /* Send a second message through the retained end, carrying the cancellation
     * capability. The receiver can use it to interrupt its next blocking receive. */
    movl $35, 448(%r12)
    movw $1, 452(%r12) /* ABI_VERSION_WIRE */
    movw $1, 454(%r12)
    movw $1, 460(%r12)
    movq $0x5678, 464(%r12)
    movl $3, 472(%r12)
    movl $1, 476(%r12)          /* one cancellation capability descriptor */
    movb $0x75, 480(%r12)
    movb $0x73, 481(%r12)
    movb $0x65, 482(%r12)
    movl %ebp, 512(%r12)
    movb $4, 516(%r12)          /* ObjectType::Cancellation */
    movb $2, 517(%r12)          /* Mode::Copy: retain SIGNAL in the sender */
    movl $0x30, 520(%r12)       /* WAIT|TRANSFER */
    leaq 448(%r12), %rax
    movq %rax, 400(%r12)
    movl $35, 408(%r12)
    movl $1, 412(%r12)
    leaq 512(%r12), %rax
    movq %rax, 416(%r12)
    movl $13, 3300(%r12)
    movl %r15d, %edi
    leaq 400(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x102, %eax
    syscall
    testq %rax, %rax
    jnz .Lipc_fail
    movl $14, 3300(%r12)

    /* Let the receiver consume the message and block on cancellation-aware receive. */
    movl $15, 3300(%r12)
    movl $0x1F0, %eax
    syscall

    /* Signal the object after the receiver has had a chance to block. */
    movl %ebp, %edi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $16, 3300(%r12)
    movl $0x105, %eax
    syscall
    testq %rax, %rax
    jnz .Lipc_fail

    /* Run the receiver so it enters its finite timeout wait. */
    xorq %rdi, %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $17, 3300(%r12)
    movl $0x1F0, %eax
    syscall

    /* Keep a runnable thread while PIT ticks expire the receiver's deadline.
     * The scheduler is cooperative, so the next yield lets the receiver consume it. */
    movl $100000000, %r14d
.Lipc_timeout_spin:
    pause
    decl %r14d
    jnz .Lipc_timeout_spin
    xorq %rdi, %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x1F0, %eax
    syscall

    /* Close the retained endpoint; the receiver's next wait must report PEER_DEAD. */
    movl %r15d, %edi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $18, 3300(%r12)
    movl $0x101, %eax
    syscall
    testq %rax, %rax
    jnz .Lipc_fail

    /* Register the init-owned echo service, accept one private connection, and receive it. */
    movl $20, 3300(%r12)
    movl $0x6f686365, 2600(%r12) /* "echo" */
    leaq 2640(%r12), %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x100, %eax
    syscall
    testq %rax, %rax
    jnz .Lipc_fail
    movl 2640(%r12), %r15d /* service listener endpoint */
    movl $21, 3300(%r12)
    movl 8(%r13), %edi     /* boot-minted service authority */
    movl %r15d, %esi
    leaq 2600(%r12), %rdx
    movl $4, %r10d
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x108, %eax
    syscall
    testq %rax, %rax
    jnz .Lipc_fail
    movl $22, 3300(%r12)

.Lipc_service_accept:
    movl $23, 3300(%r12)
    leaq 2600(%r12), %rdi
    movl $4, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x10B, %eax
    syscall
    testq %rax, %rax
    jns .Lipc_service_accepted
    cmpq $-7, %rax /* WOULD_BLOCK */
    jne .Lipc_fail
    movl $0x1F0, %eax
    syscall
    jmp .Lipc_service_accept

.Lipc_service_accepted:
    movl $24, 3300(%r12)
    movl %eax, %r15d
    leaq 1900(%r12), %rax
    movq %rax, 1600(%r12)
    movl $992, 1608(%r12)
    leaq 1700(%r12), %rax
    movq %rax, 1616(%r12)
    movq $500, 1624(%r12)
    movl $25, 3300(%r12)
    movl %r15d, %edi
    leaq 1600(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    testq %rax, %rax
    jz .Lipc_service_recv_ok
    cmpq $-2, %rax
    je .Lipc_service_recv_invalid
    cmpq $-3, %rax
    je .Lipc_service_recv_denied
    cmpq $-7, %rax
    je .Lipc_service_recv_blocked
    cmpq $-8, %rax
    je .Lipc_service_recv_timeout
    cmpq $-10, %rax
    je .Lipc_service_recv_peer_dead
    movl $37, 3300(%r12)
    jmp .Lipc_fail
.Lipc_service_recv_invalid:
    movl $32, 3300(%r12)
    jmp .Lipc_fail
.Lipc_service_recv_denied:
    movl $33, 3300(%r12)
    jmp .Lipc_fail
.Lipc_service_recv_blocked:
    movl $34, 3300(%r12)
    jmp .Lipc_fail
.Lipc_service_recv_timeout:
    movl $35, 3300(%r12)
    jmp .Lipc_fail
.Lipc_service_recv_peer_dead:
    movl $36, 3300(%r12)
    jmp .Lipc_fail
.Lipc_service_recv_ok:
    movl $26, 3300(%r12)
    cmpl $4, 1700(%r12)
    jne .Lipc_fail
    movl $27, 3300(%r12)
    cmpl $0x676e6970, 1900(%r12) /* "ping" */
    jne .Lipc_fail
    movl $28, 3300(%r12)
    leaq 2600(%r12), %rdi
    movl $4, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x109, %eax
    movl $29, 3300(%r12)
    syscall
    testq %rax, %rax
    jnz .Lipc_fail
    movl $30, 3300(%r12)
    int $0x81
    movq $1, %rdi
    movl $0x1F1, %eax
    syscall
    ud2

.Lipc_receiver:
    movl $20, 3300(%r12)       /* diagnostic stage */
    /* Endpoint 1 exists only in address space 2. */
    movl 4(%r13), %r14d

    /* RECV_ARGS at [rsp+176], result at +1200, payload buffer at +1400. */
    leaq 1400(%r12), %rax
    movq %rax, 176(%r12)
    movl $992, 184(%r12)
    leaq 1200(%r12), %rax
    movq %rax, 192(%r12)

    /* A finite blocking wait. The receiver is scheduled before the sender, so
     * the queue is empty here; SYS_RECV must block and be woken by SYS_SEND. */
    movq $500, 200(%r12)       /* timeout_ns field is scheduler ticks in this ABI */
    movl %r14d, %edi
    leaq 176(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $21, 3300(%r12)
    movl $0x103, %eax
    syscall
    testq %rax, %rax
    jnz .Lipc_fail

.Lipc_verify:
    /* Verify the bootstrap message and its one delivered capability slot. */
    cmpl $0x00637069, 1400(%r12)
    jne .Lipc_fail
    cmpl $3, 1200(%r12)
    jne .Lipc_fail
    cmpw $1, 1204(%r12)
    jne .Lipc_fail
    cmpw $1, 1206(%r12)
    jne .Lipc_fail
    cmpq $0x1234, 1208(%r12)
    jne .Lipc_fail
    cmpl $1, 1220(%r12)         /* descriptor count */
    jne .Lipc_fail
    cmpl $1, 1224(%r12)         /* SLOT_DELIVERED */
    jne .Lipc_fail
    movl 1228(%r12), %r15d      /* newly installed receiver-side handle */
    testl %r15d, %r15d
    jz .Lipc_fail

    /* Use the received capability with SYS_ENDPOINT_STATS. */
    movl %r15d, %edi
    leaq 1500(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x106, %eax
    syscall
    testq %rax, %rax
    jnz .Lipc_fail
    cmpl $1, 1520(%r12)         /* receiver owns the transferred endpoint */
    jne .Lipc_fail

    /* Receive a message sent through the transferred endpoint. */
    leaq 1900(%r12), %rax
    movq %rax, 1600(%r12)
    movl $992, 1608(%r12)
    leaq 1700(%r12), %rax
    movq %rax, 1616(%r12)
    movl $22, 3300(%r12)
    movl $10, %r15d
.Lipc_cap_recv_retry:
    movl 1228(%r12), %edi
    leaq 1600(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    testq %rax, %rax
    jz .Lipc_cap_verify
    movl $0x1F0, %eax
    syscall
    decl %r15d
    jnz .Lipc_cap_recv_retry
    jmp .Lipc_fail
.Lipc_cap_verify:
    cmpl $0x00657375, 1900(%r12) /* "use" */
    jne .Lipc_fail
    cmpl $3, 1700(%r12)
    jne .Lipc_fail
    cmpq $0x5678, 1708(%r12)
    jne .Lipc_fail
    cmpl $1, 1720(%r12)         /* one cancellation descriptor */
    jne .Lipc_fail
    cmpl $1, 1724(%r12)         /* SLOT_DELIVERED */
    jne .Lipc_fail
    movl 1728(%r12), %ebx       /* receiver-side WAIT capability */

    /* Cancellation-aware receive must block on the empty channel and resume
     * with CANCELLED after the sender signals the copied cancellation object. */
    leaq 2240(%r12), %rax
    movq %rax, 2048(%r12)
    movl $992, 2056(%r12)
    leaq 2112(%r12), %rax
    movq %rax, 2064(%r12)
    movq $500, 2072(%r12)
    movl %ebx, 2080(%r12)
    movl $23, 3300(%r12)
    movl 1228(%r12), %edi
    leaq 2048(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    cmpq $-9, %rax            /* status::CANCELLED */
    jne .Lipc_fail

    /* A finite receive without cancellation must expire on its scheduler-tick deadline. */
    movq $3, 2072(%r12)
    movl $0, 2080(%r12)
    movl $25, 3300(%r12)
    movl 1228(%r12), %edi
    leaq 2048(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    cmpq $-8, %rax            /* status::TIMED_OUT */
    jne .Lipc_fail

    /* The sender closes its peer endpoint after the timeout; this blocked receive
     * must wake with PEER_DEAD rather than waiting for its longer deadline. */
    movq $100, 2072(%r12)
    movl $26, 3300(%r12)
    movl 1228(%r12), %edi
    leaq 2048(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    cmpq $-10, %rax           /* status::PEER_DEAD */
    jne .Lipc_fail
    movl $27, 3300(%r12)

    /* Read-only code and unmapped addresses must be rejected before backing access. */
    movq $0x40000000, %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x100, %eax
    syscall
    cmpq $-32, %rax
    jne .Lipc_fail

    movq $0x40012000, %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x100, %eax
    syscall
    cmpq $-32, %rax
    jne .Lipc_fail

    /* Connect to init's echo service and send a request through the private channel. */
    movl $0x6f686365, 2600(%r12) /* "echo" */
.Lipc_service_connect:
    leaq 2600(%r12), %rdi
    movl $4, %esi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x10A, %eax
    syscall
    testq %rax, %rax
    jns .Lipc_service_connected
    cmpq $-2, %rax /* service not registered yet */
    je .Lipc_service_connect_wait
    cmpq $-7, %rax /* bounded accept queue full */
    jne .Lipc_fail
.Lipc_service_connect_wait:
    movl $0x1F0, %eax
    syscall
    jmp .Lipc_service_connect

.Lipc_service_connected:
    movl %eax, %r15d
    movl $36, 2700(%r12)
    movw $1, 2704(%r12)
    movw $1, 2706(%r12)
    movw $1, 2712(%r12)
    movq $0xBEEF, 2716(%r12)
    movl $4, 2724(%r12)
    movl $0, 2728(%r12)
    movl $0x676e6970, 2732(%r12) /* "ping" */
    leaq 2700(%r12), %rax
    movq %rax, 2780(%r12)
    movl $36, 2788(%r12)
    movl $0, 2792(%r12)
    movq $0, 2796(%r12)
    movq $0, 2804(%r12)
    movl $0, 2812(%r12)
    movl %r15d, %edi
    leaq 2780(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x102, %eax
    syscall
    testq %rax, %rax
    jnz .Lipc_fail

    addq $3584, %rsp
    int $0x81
    movq $2, %rdi
    movl $0x1F1, %eax
    syscall
    ud2

.Lipc_fail:
    movl 3300(%r12), %edi
    addq $3584, %rsp
    movl $0x1F1, %eax
    syscall
    ud2
omni8_user_blob_end:

/* Negative ring-3 program: read kernel memory from CPL 3. Expected: #PF (present, user),
 * a fatal report naming ring 3, and a failing exit status. rbx = 0x100000 (kernel image). */
    .globl omni8_user_fault_blob_start
    .globl omni8_user_fault_blob_end
omni8_user_fault_blob_start:
    movl $0x100000, %ebx
    movq (%rbx), %rax
    ud2
omni8_user_fault_blob_end:

    /* Minimal CPL3 probe for the canonical Nebula syscall binding. */
    .globl omni8_nebula_user_blob_start
    .globl omni8_nebula_user_blob_end
omni8_nebula_user_blob_start:
    movl $0x1F3, %eax
    syscall
    cmpq $3, %rax
    jne .Lnebula_user_fail
    /* Exercise a real canonical context switch from inside the syscall path. */
    movl $0x1F0, %eax
    syscall
    testq %rax, %rax
    jnz .Lnebula_user_fail
    movl $0x1F4, %eax
    syscall
    cmpq $7, %rax
    jne .Lnebula_user_fail

    /* Batch 11: create a channel pair using canonical address-space memory checks. */
    subq $2048, %rsp
    leaq 0(%rsp), %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x100, %eax
    syscall
    testq %rax, %rax
    jnz .Lnebula_user_fail
    movl 0(%rsp), %r12d
    movl 4(%rsp), %r13d

    /* Empty receive with a finite deadline must block on the canonical scheduler and time out. */
    leaq 512(%rsp), %rax
    movq %rax, 320(%rsp)
    movl $992, 328(%rsp)
    movl $0, 332(%rsp)
    leaq 1536(%rsp), %rax
    movq %rax, 336(%rsp)
    movq $1, 344(%rsp)
    movl $0, 352(%rsp)
    movl $0, 356(%rsp)
    movq $0, 360(%rsp)
    movl %r13d, %edi
    leaq 320(%rsp), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    testq %rax, %rax
    jns .Lnebula_user_fail
    movq $0, 344(%rsp)

    /* A one-byte payload in the fixed 32-byte wire header. */
    movl $33, 128(%rsp)
    movw $1, 132(%rsp)
    movw $1, 134(%rsp)
    movw $1, 140(%rsp)
    movq $0x1234, 144(%rsp)
    movl $1, 152(%rsp)
    movb 
    movl $0x1F1, %eax
    syscall
    ud2
.Lnebula_user_fail:
    movq $-1, %rdi
    movl $0x1F1, %eax
    syscall
    ud2
omni8_nebula_user_blob_end:

    .bss
    .align 8
    .globl omni8_probe_sp
    .globl omni8_probe_resume
omni8_probe_sp:     .skip 8
omni8_probe_resume: .skip 8

    .section .note.GNU-stack, "", @progbits
X', 160(%rsp)

    /* struct SendArgs at rsp+256. */
    leaq 128(%rsp), %rax
    movq %rax, 256(%rsp)
    movl $33, 264(%rsp)
    movl $0, 268(%rsp)
    movq $0, 272(%rsp)
    movq $0, 280(%rsp)
    movl $0, 288(%rsp)
    movl $0, 292(%rsp)
    movq $0, 296(%rsp)
    /* An invalid send-argument pointer must fault before touching the queue. */
    movl %r12d, %edi
    movq $1, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x102, %eax
    syscall
    testq %rax, %rax
    jns .Lnebula_user_fail

    movl %r12d, %edi
    leaq 256(%rsp), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x102, %eax
    syscall
    testq %rax, %rax
    jnz .Lnebula_user_fail

    /* struct RecvArgs at rsp+320; output and result ranges do not overlap. */
    leaq 512(%rsp), %rax
    movq %rax, 320(%rsp)
    movl $992, 328(%rsp)
    movl $0, 332(%rsp)
    leaq 1536(%rsp), %rax
    movq %rax, 336(%rsp)
    movq $0, 344(%rsp)
    movl $0, 352(%rsp)
    movl $0, 356(%rsp)
    movq $0, 360(%rsp)
    /* Invalid receive output must fault before consuming the queued message. */
    movq $1, 320(%rsp)
    movl %r13d, %edi
    leaq 320(%rsp), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    testq %rax, %rax
    jns .Lnebula_user_fail
    leaq 512(%rsp), %rax
    movq %rax, 320(%rsp)

    /* The result structure is independently authorized before queue consumption. */
    movq $1, 336(%rsp)
    movl %r13d, %edi
    leaq 320(%rsp), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    testq %rax, %rax
    jns .Lnebula_user_fail
    leaq 1536(%rsp), %rax
    movq %rax, 336(%rsp)

    movl %r13d, %edi
    leaq 320(%rsp), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    testq %rax, %rax
    jnz .Lnebula_user_fail
    cmpb 
    movl $0x1F1, %eax
    syscall
    ud2
.Lnebula_user_fail:
    movq $-1, %rdi
    movl $0x1F1, %eax
    syscall
    ud2
omni8_nebula_user_blob_end:

    .bss
    .align 8
    .globl omni8_probe_sp
    .globl omni8_probe_resume
omni8_probe_sp:     .skip 8
omni8_probe_resume: .skip 8

    .section .note.GNU-stack, "", @progbits
X', 512(%rsp)
    jne .Lnebula_user_fail
    cmpl $1, 1536(%rsp)
    jne .Lnebula_user_fail
    cmpw $1, 1540(%rsp)
    jne .Lnebula_user_fail
    cmpw $1, 1542(%rsp)
    jne .Lnebula_user_fail
    cmpq $0x1234, 1544(%rsp)
    jne .Lnebula_user_fail

    /* Revoke one endpoint, release the peer, and exercise cancellation capabilities. */
    movl %r12d, %edi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x101, %eax
    syscall
    testq %rax, %rax
    jnz .Lnebula_user_fail
    movl %r12d, %edi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x107, %eax
    syscall
    testq %rax, %rax
    jnz .Lnebula_user_fail
    movl %r13d, %edi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x107, %eax
    syscall
    testq %rax, %rax
    jnz .Lnebula_user_fail

    xorq %rdi, %rdi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x104, %eax
    syscall
    testq %rax, %rax
    js .Lnebula_user_fail
    movl %eax, %r14d
    movl %r14d, %edi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x105, %eax
    syscall
    testq %rax, %rax
    jnz .Lnebula_user_fail
    movl %r14d, %edi
    xorq %rsi, %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x107, %eax
    syscall
    testq %rax, %rax
    jnz .Lnebula_user_fail

    movl $42, %edi
    movl $0x1F1, %eax
    syscall
    ud2
.Lnebula_user_fail:
    movq $-1, %rdi
    movl $0x1F1, %eax
    syscall
    ud2
omni8_nebula_user_blob_end:

    .bss
    .align 8
    .globl omni8_probe_sp
    .globl omni8_probe_resume
omni8_probe_sp:     .skip 8
omni8_probe_resume: .skip 8

    .section .note.GNU-stack, "", @progbits
