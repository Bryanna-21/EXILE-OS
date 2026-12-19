//! Syscall dispatch. Entered from the SYSCALL stub (`arch/x86_64/syscall_entry.S`) through
//! `omni_syscall_common`, or directly by hosted tests.
//!
//! Rules enforced here:
//!  * The caller is whatever the scheduler says is running. No register or user-supplied
//!    value names the caller.
//!  * The syscall number is the full 64-bit rax; anything above `u32::MAX` is NO_SYS, it
//!    is never truncated into a valid number.
//!  * The frame is validated before it can be returned to: a user rip or rsp outside the
//!    user half terminates the thread (SYSRET with a non-canonical rcx faults in ring 0
//!    on Intel parts), and r11 is sanitised (IOPL, TF, NT, RF, VM, AC cleared; IF forced on).
//!  * A killed thread exits at the syscall boundary and never returns to user mode.
//!
//! Syscall numbers 0x1F0..=0x1F4 are PROVISIONAL scheduler/identity calls. 0x1F5..=0x1F7 are
//! debug calls, off unless `debug_syscalls` is set. The Batch 5 IPC numbers (0x100..) are
//! not wired: Batches 3-5 are Zig and hosted.

use crate::sched::{KERNEL_SPACE, Reason, Sched, SchedError, ThreadId};
use core::arch::global_asm;
use core::sync::atomic::{AtomicPtr, Ordering};

use crate::status;
use crate::sync::SpinLock;
use crate::uaccess::{Spaces, USER_TOP, UserBacking};
use nebula_scheduler_core::dispatch::KernelSlot;
use nebula_scheduler_core::kthread::StackMemory;
use nebula_scheduler_core::omni::{LegacyThreadMap, SyscallRuntime};
use nebula_scheduler_core::omni_sleep::OmniSleepResult;

global_asm!(
    include_str!("arch/x86_64/syscall_entry.S"),
    options(att_syntax)
);

unsafe extern "C" {
    pub fn omni_syscall_entry();
    fn omni_syscall_entry_end();
}

pub const SYS_YIELD: u64 = 0x1F0;
pub const SYS_EXIT: u64 = 0x1F1;
pub const SYS_SLEEP: u64 = 0x1F2;
pub const SYS_THREAD_SELF: u64 = 0x1F3;
pub const SYS_SPACE_SELF: u64 = 0x1F4;
pub const SYS_DEBUG_CHECKSUM: u64 = 0x1F5;
pub const SYS_DEBUG_FILL: u64 = 0x1F6;
pub const SYS_DEBUG_ARGS: u64 = 0x1F7;

pub const MAX_SLEEP_TICKS: u64 = 1 << 20;
pub const DEBUG_COPY_MAX: u64 = 1024;
pub const EXIT_KILLED: i64 = -128;
pub const EXIT_BAD_FRAME: i64 = -129;

/// RFLAGS bits a user thread may carry: CF PF AF ZF SF DF OF.
pub const USER_RFLAGS_KEEP: u64 = 0xCD5;
pub const RFLAGS_IF_RESERVED: u64 = 0x202;

/// Registers saved by the entry stub. Field order is the stack layout, lowest address
/// first, and is checked against the stub by tests.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct SyscallFrame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub rbp: u64,
    pub rbx: u64,
    pub r11: u64, // user rflags (hardware)
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rcx: u64, // user rip (hardware)
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rax: u64, // in: number, out: result
    pub user_rsp: u64,
}

impl SyscallFrame {
    /// Arguments: rdi, rsi, rdx, r10, r8, r9 (rcx is clobbered by SYSCALL).
    pub fn args(&self) -> [u64; 6] {
        [self.rdi, self.rsi, self.rdx, self.r10, self.r8, self.r9]
    }
}

/// Validate and sanitise the return state. False means the thread must not return.
pub fn validate_frame(f: &mut SyscallFrame) -> bool {
    if f.rcx >= USER_TOP || f.user_rsp >= USER_TOP {
        return false;
    }
    f.r11 = (f.r11 & USER_RFLAGS_KEEP) | RFLAGS_IF_RESERVED;
    true
}

pub struct Kernel {
    pub sched: Sched,
    pub spaces: SpinLock<Spaces>,
    backing: &'static dyn UserBacking,
    debug_syscalls: bool,
}

impl Kernel {
    pub const fn new(backing: &'static dyn UserBacking, debug_syscalls: bool) -> Self {
        Kernel {
            sched: Sched::new(),
            spaces: SpinLock::new(Spaces::new()),
            backing,
            debug_syscalls,
        }
    }

    /// Entry point for one syscall. Writes the result to `f.rax`. Does not return if the
    /// thread exits, is killed, or presented an invalid frame.
    pub fn syscall(&self, f: &mut SyscallFrame) {
        let caller = match self.sched.current() {
            Some(c) => c,
            None => {
                f.rax = status::INVALID_STATE as u64;
                return;
            }
        };
        if !validate_frame(f) {
            self.sched.exit_current(EXIT_BAD_FRAME);
        }
        let nr = f.rax;
        let args = f.args();
        f.rax = self.dispatch(caller, nr, args) as u64;
        if self.sched.is_killed(caller) {
            self.sched.exit_current(EXIT_KILLED);
        }
    }

    fn dispatch(&self, caller: ThreadId, nr: u64, a: [u64; 6]) -> i64 {
        if nr > u32::MAX as u64 {
            return status::NO_SYS;
        }
        match nr {
            SYS_YIELD => match self.sched.yield_now() {
                Ok(()) => status::OK,
                Err(_) => status::INVALID_STATE,
            },
            SYS_EXIT => self.sched.exit_current(a[0] as i64),
            SYS_SLEEP => {
                if a[0] > MAX_SLEEP_TICKS {
                    return status::INVALID_ARGUMENT;
                }
                match self.sched.sleep_ticks(a[0]) {
                    Ok(Reason::Timeout) => status::OK,
                    Ok(Reason::Woken) => 1,
                    Ok(_) => status::CANCELLED,
                    Err(SchedError::InvalidState) => status::INVALID_STATE,
                    Err(_) => status::INTERNAL,
                }
            }
            SYS_THREAD_SELF => caller.raw() as i64,
            SYS_SPACE_SELF => self
                .sched
                .space_of(caller)
                .map(|s| s as i64)
                .unwrap_or(status::INTERNAL),
            SYS_DEBUG_CHECKSUM | SYS_DEBUG_FILL | SYS_DEBUG_ARGS if !self.debug_syscalls => {
                status::NO_SYS
            }
            SYS_DEBUG_CHECKSUM => self.debug_checksum(caller, a[0], a[1]),
            SYS_DEBUG_FILL => self.debug_fill(caller, a[0], a[1], a[2]),
            SYS_DEBUG_ARGS => {
                let mut sum = 0u64;
                for (i, v) in a.iter().enumerate() {
                    sum = sum.wrapping_add(v.wrapping_mul(i as u64 + 1));
                }
                (sum & 0x7FFF_FFFF_FFFF_FFFF) as i64
            }
            _ => status::NO_SYS,
        }
    }

    fn space_pair(&self, caller: ThreadId) -> Option<(u16, u16)> {
        let s = self.sched.space_of(caller)?;
        if s == KERNEL_SPACE {
            return None;
        }
        Some((s, self.sched.loaded_space()))
    }

    fn debug_checksum(&self, caller: ThreadId, addr: u64, len: u64) -> i64 {
        if len > DEBUG_COPY_MAX {
            return status::INVALID_ARGUMENT;
        }
        let Some((space, loaded)) = self.space_pair(caller) else {
            return status::ACCESS_DENIED;
        };
        let mut buf = [0u8; DEBUG_COPY_MAX as usize];
        let out = &mut buf[..len as usize];
        let spaces = self.spaces.lock();
        match spaces.copy_from_user(self.backing, space, loaded, addr, out) {
            Ok(()) => out.iter().map(|&b| b as i64).sum(),
            Err(e) => e.status(),
        }
    }

    fn debug_fill(&self, caller: ThreadId, addr: u64, len: u64, byte: u64) -> i64 {
        if len > DEBUG_COPY_MAX || byte > 255 {
            return status::INVALID_ARGUMENT;
        }
        let Some((space, loaded)) = self.space_pair(caller) else {
            return status::ACCESS_DENIED;
        };
        let buf = [byte as u8; DEBUG_COPY_MAX as usize];
        let spaces = self.spaces.lock();
        match spaces.copy_to_user(self.backing, space, loaded, addr, &buf[..len as usize]) {
            Ok(()) => status::OK,
            Err(e) => e.status(),
        }
    }
}

/// Canonical Nebula syscall binding. The slot and identity map must outlive all
/// syscall entry; the slot must already be pinned, installed and equipped with CPU hooks.
pub struct NebulaSyscallBinding<const N: usize, M: StackMemory + Send + 'static> {
    runtime: SyscallRuntime<'static, N, M>,
    identities: *mut LegacyThreadMap<N>,
    exit_hook: AtomicPtr<()>,
}

impl<const N: usize, M: StackMemory + Send + 'static> NebulaSyscallBinding<N, M> {
    /// # Safety
    /// slot and identities must be static. The caller must serialize every mutable
    /// identity-map operation against syscall dispatch; no map mutation may overlap
    /// a syscall that reads the map. The slot must remain pinned and installed.
    pub const unsafe fn new(
        slot: &'static KernelSlot<N, M>,
        identities: *mut LegacyThreadMap<N>,
    ) -> Self {
        Self {
            // SAFETY: forwarded from this constructor's lifetime/pinning contract.
            runtime: unsafe { SyscallRuntime::new(slot) },
            identities,
            exit_hook: AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// Install the process-table observer called after canonical termination is accepted.
    /// Must be configured during single-CPU boot before the binding is published.
    pub fn install_exit_hook(&self, hook: fn(u32, i32)) {
        self.exit_hook
            .store(hook as *const () as *mut (), Ordering::Release);
    }
}

static NEBULA_CONTEXT: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());
static NEBULA_DISPATCH: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

type NebulaDispatchFn = unsafe extern "C" fn(*const (), *mut SyscallFrame) -> bool;

/// Install the canonical runtime as the primary Batch 7 syscall authority.
/// Unknown calls may still be handled by the optional extension hook; they never
/// fall back to Batch 7's private scheduler once this binding is installed.
pub fn install_nebula_syscall_binding<const N: usize, M: StackMemory + Send + 'static>(
    binding: &'static NebulaSyscallBinding<N, M>,
) {
    // Installation is a boot-time, single-writer operation and must precede user entry.
    // Publish the monomorphized callback first; the context pointer is the release-published
    // readiness flag observed by syscall entry.
    if NEBULA_CONTEXT.load(Ordering::Acquire).is_null() {
        NEBULA_DISPATCH.store(
            dispatch_nebula::<N, M> as *const () as *mut (),
            Ordering::Relaxed,
        );
        NEBULA_CONTEXT.store(binding as *const _ as *mut (), Ordering::Release);
    }
}

unsafe extern "C" fn dispatch_nebula<const N: usize, M: StackMemory + Send + 'static>(
    context: *const (),
    frame: *mut SyscallFrame,
) -> bool {
    if context.is_null() || frame.is_null() {
        return false;
    }
    // SAFETY: install_nebula_syscall_binding publishes a static binding of this monomorph.
    let binding = unsafe { &*(context as *const NebulaSyscallBinding<N, M>) };
    if binding.identities.is_null() {
        return false;
    }
    // SAFETY: the syscall entry stub owns this frame exclusively for this invocation.
    let f = unsafe { &mut *frame };
    if !validate_frame(f) {
        // SAFETY: the canonical current thread is the authority; an invalid user frame
        // must never return to CPL3.
        unsafe { binding.runtime.exit_current(EXIT_BAD_FRAME as i32) };
    }
    // Keep the map borrow scoped to this lookup. No identity-map reference may remain
    // live across a yield, sleep, exit or preemption/context switch.
    let caller = {
        // SAFETY: the binding constructor and single-CPU serialization contract apply.
        let identities = unsafe { &*binding.identities };
        binding.runtime.current_legacy_id(identities)
    };
    let Some(caller) = caller else {
        f.rax = status::INVALID_STATE as u64;
        return true;
    };
    let number = f.rax;
    if number > u32::MAX as u64 {
        f.rax = status::NO_SYS as u64;
        return true;
    }
    let args = f.args();
    let handled = match number {
        SYS_YIELD => {
            let still_current = {
                // SAFETY: this immutable map borrow ends before the context switch below.
                let identities = unsafe { &*binding.identities };
                binding.runtime.current_legacy_id(identities) == Some(caller)
            };
            if !still_current {
                f.rax = status::INVALID_STATE as u64;
            } else {
                // SAFETY: syscall entry has IF masked; no identity-map borrow crosses yield.
                f.rax = match unsafe { binding.runtime.yield_now() } {
                    Ok(()) => status::OK as u64,
                    Err(_) => status::INTERNAL as u64,
                };
            }
            true
        }
        SYS_EXIT => {
            let exit_status = args[0] as i64;
            if !(i32::MIN as i64..=i32::MAX as i64).contains(&exit_status) {
                f.rax = status::INVALID_ARGUMENT as u64;
            } else {
                let still_current = {
                    // SAFETY: this immutable map borrow ends before the non-returning exit.
                    let identities = unsafe { &*binding.identities };
                    binding.runtime.current_legacy_id(identities) == Some(caller)
                };
                if still_current {
                    let hook = binding.exit_hook.load(Ordering::Acquire);
                    // SAFETY: the hook is installed before the binding is published and remains
                    // immutable for the lifetime of this static syscall binding.
                    let hook = if hook.is_null() {
                        None
                    } else {
                        Some(unsafe { core::mem::transmute::<*mut (), fn(u32, i32)>(hook) })
                    };
                    // SAFETY: identity was checked immediately before exit; the adapter rechecks
                    // it and invokes the observer only after the canonical scheduler accepts exit.
                    let result = unsafe {
                        binding.runtime.exit_legacy_with_ptr(
                            binding.identities,
                            caller,
                            exit_status as i32,
                            |legacy_id, status| {
                                if let Some(hook) = hook {
                                    hook(legacy_id, status);
                                }
                            },
                        )
                    };
                    if result.is_ok() {
                        unreachable!("canonical process exit unexpectedly returned");
                    }
                }
                f.rax = status::INVALID_STATE as u64;
            }
            true
        }
        SYS_SLEEP => {
            if args[0] > MAX_SLEEP_TICKS {
                f.rax = status::INVALID_ARGUMENT as u64;
            } else {
                let still_current = {
                    // SAFETY: this immutable map borrow ends before sleep can switch contexts.
                    let identities = unsafe { &*binding.identities };
                    binding.runtime.current_legacy_id(identities) == Some(caller)
                };
                if !still_current {
                    f.rax = status::INVALID_STATE as u64;
                } else {
                    // SAFETY: syscall entry has IF masked; the adapter owns the canonical sleep.
                    f.rax = match unsafe { binding.runtime.sleep_current_translated(args[0]) } {
                        Ok(OmniSleepResult::Immediate | OmniSleepResult::Timeout) => {
                            status::OK as u64
                        }
                        Ok(OmniSleepResult::Woken) => 1,
                        Ok(OmniSleepResult::Cancelled) => status::CANCELLED as u64,
                        Ok(OmniSleepResult::Unresolved) => status::INTERNAL as u64,
                        Err(_) => status::INTERNAL as u64,
                    };
                }
            }
            true
        }
        SYS_THREAD_SELF => {
            // Preserve the Batch 7 ABI: THREAD_SELF returns the canonical scheduler
            // ThreadId, not the synthetic legacy identity used only for adapter lookup.
            f.rax = binding
                .runtime
                .current()
                .map(|(_, thread_id)| thread_id.0)
                .unwrap_or(status::INVALID_STATE as u64);
            true
        }
        SYS_SPACE_SELF => {
            // SAFETY: address-space lookup is non-blocking; the borrow ends before preempt_point.
            let identities = unsafe { &*binding.identities };
            f.rax = match binding.runtime.address_space_of_legacy(identities, caller) {
                Ok(Some(space)) => space as u64,
                Ok(None) => status::INVALID_STATE as u64,
                Err(_) => status::INTERNAL as u64,
            };
            true
        }
        _ => false,
    };
    if handled && number != SYS_EXIT {
        // SAFETY: called at the syscall return boundary with the canonical slot installed.
        let _ = unsafe { binding.runtime.preempt_point() };
    }
    handled
}

static KERNEL: AtomicPtr<Kernel> = AtomicPtr::new(core::ptr::null_mut());

/// Optional outer dispatcher for kernel extensions such as Batch 11 IPC.
/// The hook owns routing for all syscall numbers and must delegate unknown calls itself.
pub type SyscallHook = unsafe extern "C" fn(*mut SyscallFrame);
static SYSCALL_HOOK: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Install or clear the syscall extension dispatcher before entering user mode.
pub fn install_syscall_hook(hook: Option<SyscallHook>) {
    let ptr = hook.map_or(core::ptr::null_mut(), |f| f as *const () as *mut ());
    SYSCALL_HOOK.store(ptr, Ordering::Release);
}

/// Make `k` the kernel the SYSCALL stub dispatches into.
pub fn install_kernel(k: &'static Kernel) {
    KERNEL.store(k as *const Kernel as *mut Kernel, Ordering::Release);
}

/// Called by the entry stub with a pointer to the frame it pushed.
///
/// # Safety
/// `frame` must be null or point to a valid, exclusively owned `SyscallFrame`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omni_syscall_common(frame: *mut SyscallFrame) {
    if frame.is_null() {
        return;
    }
    // SAFETY: caller contract.
    let f = unsafe { &mut *frame };
    let nebula_context = NEBULA_CONTEXT.load(Ordering::Acquire);
    if !nebula_context.is_null() {
        let dispatch_ptr = NEBULA_DISPATCH.load(Ordering::Acquire);
        if !dispatch_ptr.is_null() {
            // SAFETY: install_nebula_syscall_binding stores only dispatch_nebula monomorphs.
            let dispatch: NebulaDispatchFn = unsafe { core::mem::transmute(dispatch_ptr) };
            // SAFETY: the context and callback are published together before user entry.
            if unsafe { dispatch(nebula_context, frame) } {
                return;
            }
        }
        let extension = SYSCALL_HOOK.load(Ordering::Acquire);
        if !extension.is_null() {
            // SAFETY: install_syscall_hook stores only a SyscallHook function pointer.
            let dispatch: SyscallHook = unsafe { core::mem::transmute(extension) };
            // SAFETY: the entry stub supplied the exclusively owned frame.
            unsafe { dispatch(frame) };
        } else {
            f.rax = status::NO_SYS as u64;
        }
        return;
    }
    let hook = SYSCALL_HOOK.load(Ordering::Acquire);
    if !hook.is_null() {
        // SAFETY: install_syscall_hook stores only a SyscallHook function pointer.
        let dispatch: SyscallHook = unsafe { core::mem::transmute(hook) };
        // SAFETY: the entry stub supplied the exclusively owned frame.
        unsafe { dispatch(frame) };
        return;
    }
    let k = KERNEL.load(Ordering::Acquire);
    if k.is_null() {
        f.rax = status::NO_SYS as u64;
        return;
    }
    // SAFETY: only `install_kernel` stores here, and it takes a 'static reference.
    unsafe { (*k).syscall(f) }
}

/// Bytes of the entry stub, for static checks.
pub fn entry_stub_bytes() -> &'static [u8] {
    let start = omni_syscall_entry as *const () as usize;
    let end = omni_syscall_entry_end as *const () as usize;
    // SAFETY: both symbols delimit the stub in the same text section.
    unsafe { core::slice::from_raw_parts(start as *const u8, end - start) }
}

/// Per-CPU block the stub addresses through %gs. Offsets are fixed by the stub.
#[repr(C)]
pub struct PerCpu {
    pub kernel_rsp: u64,
    pub user_rsp: u64,
}

#[cfg(test)]
mod nebula_binding_tests {
    use super::*;
    use nebula_scheduler_core::kstack::{GUARD_BYTES, StackPool};
    use nebula_scheduler_core::kthread::{Config, MemError, ThreadParams};
    use nebula_scheduler_core::omni::{CreateLegacyError, IdentityMapError};
    use nebula_scheduler_core::thread::Priority;
    use std::boxed::Box;
    use std::vec;
    use std::vec::Vec;

    const BASE: u64 = 0x20_0000;
    const STACK: u64 = 16 * 1024;
    const SLOT_BYTES: u64 = STACK + GUARD_BYTES;
    const ENTRY: u64 = 0x10_2000;

    struct Mem(Vec<u8>);
    impl StackMemory for Mem {
        fn write(&mut self, addr: u64, data: &[u8]) -> Result<(), MemError> {
            let start = addr.checked_sub(BASE).ok_or(MemError)? as usize;
            let end = start.checked_add(data.len()).ok_or(MemError)?;
            self.0
                .get_mut(start..end)
                .ok_or(MemError)?
                .copy_from_slice(data);
            Ok(())
        }
        fn zero(&mut self, addr: u64, len: u64) -> Result<(), MemError> {
            let start = addr.checked_sub(BASE).ok_or(MemError)? as usize;
            let end = start.checked_add(len as usize).ok_or(MemError)?;
            self.0.get_mut(start..end).ok_or(MemError)?.fill(0);
            Ok(())
        }
    }

    #[test]
    fn syscall_entry_uses_canonical_current_identity_and_address_space() {
        const N: usize = 4;
        let slot = Box::leak(Box::new(KernelSlot::<N, Mem>::new()));
        let pool = StackPool::new(BASE, N as u64 * SLOT_BYTES, STACK, 1 << 30).unwrap();
        let config = Config {
            text_start: 0x10_0000,
            text_end: 0x11_0000,
            trampoline: 0x10_0100,
        };
        slot.install(
            nebula_scheduler_core::dispatch::Kernel::new(
                config,
                pool,
                Mem(vec![0; (N as u64 * SLOT_BYTES) as usize]),
            )
            .unwrap(),
        );

        let identities = Box::leak(Box::new(LegacyThreadMap::<N>::new()));
        // SAFETY: the slot is leaked above and remains installed for the test lifetime.
        let runtime = unsafe { SyscallRuntime::new(slot) };
        runtime
            .create_legacy(
                identities,
                0x0001_0000,
                ThreadParams {
                    entry: ENTRY,
                    arg: 0,
                    priority: Priority::new(3).unwrap(),
                },
                7,
            )
            .unwrap();
        slot.with(|kernel| {
            kernel.sched_mut().schedule().unwrap();
        });
        assert!(matches!(
            runtime.create_legacy(
                identities,
                0x0001_0000,
                ThreadParams {
                    entry: ENTRY,
                    arg: 0,
                    priority: Priority::new(3).unwrap(),
                },
                7,
            ),
            Err(CreateLegacyError::Identity(
                IdentityMapError::DuplicateLegacyId
            ))
        ));
        assert_eq!(slot.with(|kernel| kernel.sched().handle_at(1)), None);

        let binding = Box::leak(Box::new(unsafe {
            NebulaSyscallBinding::new(slot, identities as *mut _)
        }));
        let mut frame = SyscallFrame {
            rax: SYS_THREAD_SELF,
            rcx: 0x10_1000,
            user_rsp: 0x20_0000,
            ..SyscallFrame::default()
        };
        // SAFETY: the binding and its kernel slot were intentionally leaked for this test.
        assert!(unsafe { dispatch_nebula::<N, Mem>(binding as *const _ as *const (), &mut frame) });
        assert_eq!(frame.rax, runtime.current().unwrap().1.0);

        frame.rax = SYS_SPACE_SELF;
        // SAFETY: same static binding and exclusively owned frame.
        assert!(unsafe { dispatch_nebula::<N, Mem>(binding as *const _ as *const (), &mut frame) });
        assert_eq!(frame.rax, 7);
    }
}
