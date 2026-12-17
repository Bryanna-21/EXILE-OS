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
 *   create a channel pair, send a three-byte message, receive it, verify the result,
 *   then exercise the DPL-3 interrupt and the existing exit syscall.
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
    /* Endpoint 0 was provisioned only in address space 1. */
    movl 0(%r13), %r14d

    /* Wire header (32 bytes) + payload "ipc" at [rsp+64]. */
    movl $35, 64(%r12)
    movw $1, 68(%r12)
    movw $1, 70(%r12)
    movw $1, 76(%r12)
    movq $0x1234, 80(%r12)
    movl $3, 88(%r12)
    movl $0, 92(%r12)
    movb $0x69, 96(%r12)
    movb $0x70, 97(%r12)
    movb $0x63, 98(%r12)

    /* SEND_ARGS at [rsp+112]. */
    leaq 64(%r12), %rax
    movq %rax, 112(%r12)
    movl $35, 120(%r12)

    /* Batch 11 SYS_SEND(0x102). */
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

    /* Let the receiver in address space 2 run. */
    movl $0x1F0, %eax
    syscall
    int $0x81
    movq $1, %rdi
    movl $0x1F1, %eax
    syscall
    ud2

.Lipc_receiver:
    /* Endpoint 1 exists only in address space 2. */
    movl 4(%r13), %r14d

    /* RECV_ARGS at [rsp+176], result at +1200, payload buffer at +1400. */
    leaq 1400(%r12), %rax
    movq %rax, 176(%r12)
    movl $992, 184(%r12)
    leaq 1200(%r12), %rax
    movq %rax, 192(%r12)

    /* Retry WOULD_BLOCK while yielding to the sender. */
    movl $10, %r15d
.Lipc_recv_retry:
    movl %r14d, %edi
    leaq 176(%r12), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    xorq %r8, %r8
    xorq %r9, %r9
    movl $0x103, %eax
    syscall
    testq %rax, %rax
    jz .Lipc_verify
    movl $0x1F0, %eax
    syscall
    decl %r15d
    jnz .Lipc_recv_retry
    jmp .Lipc_fail

.Lipc_verify:
    /* Verify payload, operation, kind, and request id returned by the kernel. */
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

    addq $3584, %rsp
    int $0x81
    movq $2, %rdi
    movl $0x1F1, %eax
    syscall
    ud2

.Lipc_fail:
    addq $3584, %rsp
    movq $99, %rdi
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

    .bss
    .align 8
    .globl omni8_probe_sp
    .globl omni8_probe_resume
omni8_probe_sp:     .skip 8
omni8_probe_resume: .skip 8

    .section .note.GNU-stack, "", @progbits
