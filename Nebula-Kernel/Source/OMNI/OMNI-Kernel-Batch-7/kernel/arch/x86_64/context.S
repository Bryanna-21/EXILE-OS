# x86-64 context switch (AT&T syntax, System V AMD64). Included with global_asm!.
#
# void omni_switch_context(usize *save_rsp /* rdi */, usize new_rsp /* rsi */)
#
# Saves the callee-saved registers in Nebula's canonical EUK order. The resulting
# stack frame is [r15, r14, r13, r12, rbp, rbx, return-address], exactly matching
# the first seven words of EUK's context contract. RFLAGS are deliberately NOT
# saved here: callers must enter with interrupts disabled and restore their own
# interrupt state after the switch. Address-space and extended-register state are
# managed by their respective runtime layers.

    .text
    .globl omni_switch_context
    .type omni_switch_context, @function
omni_switch_context:
    pushq %rbx
    pushq %rbp
    pushq %r12
    pushq %r13
    pushq %r14
    pushq %r15
    movq %rsp, (%rdi)
    movq %rsi, %rsp
    popq %r15
    popq %r14
    popq %r13
    popq %r12
    popq %rbp
    popq %rbx
    ret
    .size omni_switch_context, .-omni_switch_context

# First entry of a new thread: reached by the `ret` of omni_switch_context, with
#   r12 = entry function   (extern "C" fn(usize))
#   r13 = its argument
#   r14 = exit hook        (extern "C" fn(usize) -> !), called if the entry returns
#   r15 = the hook's argument
# rsp is 16-byte aligned here, so `call` leaves the callee with rsp = 8 mod 16 as the ABI
# requires.
    .globl omni_thread_trampoline
    .type omni_thread_trampoline, @function
omni_thread_trampoline:
    movq %r13, %rdi
    callq *%r12
    movq %r15, %rdi
    callq *%r14
    ud2
    .size omni_thread_trampoline, .-omni_thread_trampoline

