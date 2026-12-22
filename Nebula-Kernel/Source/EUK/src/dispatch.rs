//! Scheduler dispatch: connects `Scheduler` (policy, thread lifecycle) and
//! `KThreadStacks` (stacks, saved stack pointers) to the architecture's
//! context switch. SPDX-License-Identifier: Apache-2.0
//!
//! One authority: the `Scheduler` owns the only `ThreadTable`, all thread
//! states, queues and `on_cpu`. `KThreadStacks` owns only stack metadata keyed by
//! `Handle`. `Kernel` just owns both and sequences them.
//!
//! # The switch protocol (three separate steps)
//! 1. `plan_switch` (bookkeeping, under the lock): `Scheduler::schedule` picks
//!    the next thread; the outgoing thread stays `on_cpu`; the plan holds where to
//!    save the outgoing stack pointer and which stack pointer to load. The
//!    outgoing thread is recorded as `pending_prev`.
//! 2. `switch::switch_context` (assembly, lock RELEASED, interrupts disabled).
//! 3. `complete_switch` (bookkeeping, under the lock, executed on the INCOMING
//!    thread's stack): `Scheduler::switch_complete(prev)` clears `prev.on_cpu`.
//!    A resumed thread runs this right after `switch_context` returns; a new
//!    thread runs it from the trampoline's first-run hook.
//!
//! Only after step 3 can a terminated thread be reaped and its stack scrubbed and
//! freed, so a stack is never reclaimed while code is still running on it.
//!
//! # Interrupts and locking (per CPU; SMP since Mission C5)
//! There is one `Kernel` (scheduler + stacks + `pending_prev`) PER CPU, held in a [`Cluster`].
//! `pending_prev` is therefore per CPU: two CPUs can be mid-switch at the same time and never share
//! the slot. The scheduler lock (`KernelSlot`'s spinlock) is NEVER held across the switch.
//! Interrupts must stay disabled on *that CPU* from `plan_switch` until the incoming thread's
//! `complete_switch`; other CPUs may take this CPU's lock in the window (remote wake, migration)
//! but cannot run this CPU's threads, because only the owning CPU pops its own queues and a
//! thread belongs to exactly one CPU's table.
//! When [`CpuHooks`] are installed `KernelSlot::with` also masks local interrupts and disables
//! preemption for the critical section, so the timer interrupt (which calls `tick`) can never
//! deadlock against a holder on the same CPU. The context switch saves and restores FPU/SSE
//! state eagerly through the hooks. The incoming thread inherits no lock and IF=0; a new
//! thread's first-run hook is where it re-enables interrupts.
use crate::kstack::StackPool;
use crate::kthread::{Config, Error, KThreadStacks, StackMemory, ThreadParams};
use crate::sched::{BlockOutcome, Scheduler, SleepOutcome, WakeOutcome};
use crate::spin::SpinLock;
use crate::thread::{AddressSpaceId, BlockReason, Handle, State, ThreadId};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Size of one saved FPU/SSE/XSAVE image (matches `smp::fpu::FPU_AREA_BYTES`).
pub const FPU_BYTES: usize = 1024;

#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub struct FpuArea(pub [u8; FPU_BYTES]);
impl FpuArea {
    pub const ZERO: Self = Self([0; FPU_BYTES]);
}

/// Per-CPU services the dispatcher needs but must not depend on directly (so this file stays
/// usable on a single-CPU kernel and in host tests). Installed once by the SMP boot path.
pub struct CpuHooks {
    pub cpu_id: fn() -> usize,
    pub irq_save: fn() -> bool,
    pub irq_restore: fn(bool),
    pub preempt_disable: fn(),
    pub preempt_enable: fn(),
    /// Writes the clean FPU state for a new thread into the area.
    pub fpu_init: unsafe fn(*mut u8),
    /// Saves the live FPU state into `prev`, loads `next`. IF=0 and both pointers valid.
    pub fpu_switch: unsafe fn(*mut u8, *const u8),
    /// Sets this CPU's "reschedule wanted" flag (tick or wake-up decided it).
    pub set_resched: fn(),
    /// Consumes this CPU's flag (set by `set_resched` or by a reschedule IPI).
    pub take_resched: fn() -> bool,
    /// Asks another CPU to run its scheduler (reschedule IPI).
    pub kick_cpu: fn(usize),
    /// Installs the incoming thread's address-space and privilege-transition stack before
    /// switching RSP. Called with interrupts disabled and no scheduler lock held.
    pub switch_thread: fn(Handle, u64, AddressSpaceId),
    /// Runs on the incoming stack after the outgoing scheduler transition is complete.
    pub switch_complete: fn(Option<Handle>),
}

static HOOKS: AtomicUsize = AtomicUsize::new(0);

/// Installs the hooks. First call wins; returns false if hooks were already installed.
pub fn install_hooks(h: &'static CpuHooks) -> bool {
    HOOKS
        .compare_exchange(
            0,
            h as *const CpuHooks as usize,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
}

fn hooks() -> Option<&'static CpuHooks> {
    let p = HOOKS.load(Ordering::Acquire);
    // SAFETY: only `install_hooks` stores here, always a `&'static CpuHooks`.
    (p != 0).then(|| unsafe { &*(p as *const CpuHooks) })
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn uninstall_hooks_for_tests() {
    HOOKS.store(0, Ordering::SeqCst);
}

/// What the architecture layer must do for one switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchPlan {
    /// Identity of the incoming scheduler thread.
    pub next: Handle,
    /// Top of the incoming thread's owned kernel stack (for TSS.RSP0 and SYSCALL entry).
    pub next_stack_top: u64,
    /// Address-space identity owned by the incoming thread.
    pub next_address_space: AddressSpaceId,
    /// Where the switch routine stores the outgoing stack pointer.
    pub prev_sp_slot: *mut u64,
    /// Stack pointer of the thread to resume.
    pub next_sp: u64,
    /// Where the outgoing context's FPU state is saved.
    pub prev_fpu: *mut u8,
    /// FPU state of the thread to resume.
    pub next_fpu: *const u8,
}

pub struct Kernel<const N: usize, M: StackMemory> {
    sched: Scheduler<N>,
    stacks: KThreadStacks<N>,
    mem: M,
    pending_prev: Option<Handle>,
    /// Receives the stack pointer of the bootstrap context (never a thread).
    boot_sp: u64,
    switches: u64,
    /// CPU this kernel instance belongs to.
    cpu: usize,
    /// Saved FPU state per thread slot, and for the bootstrap context.
    fpu: [FpuArea; N],
    boot_fpu: FpuArea,
}

impl<const N: usize, M: StackMemory> Kernel<N, M> {
    pub fn new(cfg: Config, pool: StackPool, mem: M) -> Result<Self, Error> {
        Ok(Self {
            sched: Scheduler::new(),
            stacks: KThreadStacks::new(cfg, pool)?,
            mem,
            pending_prev: None,
            boot_sp: 0,
            switches: 0,
            cpu: 0,
            fpu: [FpuArea::ZERO; N],
            boot_fpu: FpuArea::ZERO,
        })
    }

    /// Binds this instance to `cpu` (per-CPU kernels, Mission C5).
    pub fn with_cpu(mut self, cpu: usize) -> Self {
        self.cpu = cpu;
        self.sched.set_cpu(cpu as u32);
        self
    }
    pub fn cpu(&self) -> usize {
        self.cpu
    }

    fn init_fpu(&mut self, h: Handle) {
        if let (Some(hk), Some(area)) = (hooks(), self.fpu.get_mut(h.index())) {
            // SAFETY: the area is exclusively owned by this (locked) kernel and is 64-byte
            // aligned, FPU_BYTES long.
            unsafe { (hk.fpu_init)(area.0.as_mut_ptr()) };
        }
    }

    pub fn sched(&self) -> &Scheduler<N> {
        &self.sched
    }
    pub fn sched_mut(&mut self) -> &mut Scheduler<N> {
        &mut self.sched
    }
    pub fn stacks(&self) -> &KThreadStacks<N> {
        &self.stacks
    }
    pub fn switch_count(&self) -> u64 {
        self.switches
    }
    pub fn boot_sp(&self) -> u64 {
        self.boot_sp
    }
    pub fn switch_pending(&self) -> bool {
        self.pending_prev.is_some()
    }

    pub fn create(&mut self, p: ThreadParams) -> Result<Handle, Error> {
        self.create_in_space(p, crate::thread::KERNEL_ADDRESS_SPACE)
    }

    /// Creates a thread with explicit address-space ownership metadata. This records identity
    /// only; `CpuHooks::switch_thread` remains responsible for real address-space activation.
    pub fn create_in_space(
        &mut self,
        p: ThreadParams,
        address_space: crate::thread::AddressSpaceId,
    ) -> Result<Handle, Error> {
        let h = self
            .stacks
            .create_in_space(&mut self.sched, &mut self.mem, p, address_space)?;
        self.init_fpu(h);
        Ok(h)
    }

    pub fn address_space_of(&self, h: Handle) -> Result<crate::thread::AddressSpaceId, Error> {
        self.sched.address_space_of(h).map_err(Error::from)
    }

    pub fn create_idle(&mut self, entry: u64, arg: u64) -> Result<Handle, Error> {
        let h = self
            .stacks
            .create_idle(&mut self.sched, &mut self.mem, entry, arg)?;
        self.init_fpu(h);
        Ok(h)
    }

    /// Scrubs and reclaims a terminated, off-CPU thread. See `KThreadStacks::destroy`.
    pub fn destroy(&mut self, h: Handle) -> Result<i32, Error> {
        self.stacks.destroy(&mut self.sched, &mut self.mem, h)
    }

    /// Reclaims every terminated thread that has finished switching away and
    /// reports `(id, exit status)` for each. Threads still on their stack are
    /// skipped (they are picked up on a later call).
    pub fn reap_terminated(&mut self, mut report: impl FnMut(ThreadId, i32)) -> usize {
        let mut n = 0;
        for i in 0..self.sched.capacity() {
            let Some(h) = self.sched.handle_at(i) else {
                continue;
            };
            let Ok(t) = self.sched.thread(h) else {
                continue;
            };
            if t.state() != State::Terminated || self.sched.reap_ready(h).is_err() {
                continue;
            }
            let id = t.id();
            if let Ok(status) = self.destroy(h) {
                report(id, status);
                n += 1;
            }
        }
        n
    }

    /// Step 1: choose the next thread. `Ok(None)` means the same thread keeps
    /// running (no switch). Refuses to plan while a previous switch is still
    /// pending, and then changes nothing.
    pub fn plan_switch(&mut self) -> Result<Option<SwitchPlan>, Error> {
        if self.pending_prev.is_some() {
            return Err(Error::SwitchInProgress);
        }
        let sw = self.sched.schedule()?;
        if !sw.is_switch() {
            return Ok(None);
        }
        let next_sp = self.stacks.saved_sp(sw.next)?;
        let next_stack_top = self.stacks.stack(sw.next)?.top();
        let next_address_space = self.sched.address_space_of(sw.next)?;
        let prev_sp_slot = match sw.prev {
            Some(p) => self.stacks.saved_sp_slot(p)?,
            None => &mut self.boot_sp as *mut u64,
        };
        let next_fpu = self
            .fpu
            .get(sw.next.index())
            .ok_or(Error::Corrupt)?
            .0
            .as_ptr();
        let prev_fpu = match sw.prev {
            Some(p) => self
                .fpu
                .get_mut(p.index())
                .ok_or(Error::Corrupt)?
                .0
                .as_mut_ptr(),
            None => self.boot_fpu.0.as_mut_ptr(),
        };
        self.pending_prev = sw.prev;
        self.switches += 1;
        Ok(Some(SwitchPlan {
            next: sw.next,
            next_stack_top,
            next_address_space,
            prev_sp_slot,
            next_sp,
            prev_fpu,
            next_fpu,
        }))
    }

    /// Step 3: the switch away from the previous thread has finished. A no-op
    /// when nothing is pending (first dispatch from the bootstrap context).
    pub fn complete_switch_prev(&mut self) -> Result<Option<Handle>, Error> {
        let prev = self.pending_prev.take();
        if let Some(h) = prev {
            self.sched.switch_complete(h)?;
        }
        Ok(prev)
    }

    pub fn complete_switch(&mut self) -> Result<(), Error> {
        self.complete_switch_prev().map(|_| ())
    }

    /// Scheduler and stack accounting must agree. Call at quiescent points.
    pub fn check_accounting(&self) -> Result<(), &'static str> {
        self.stacks.check_accounting(&self.sched)
    }

    /// Slot for the current thread's saved stack pointer (host tests use it to
    /// return to the bootstrap context).
    #[cfg(test)]
    pub(crate) fn current_sp_slot(&mut self) -> Result<*mut u64, Error> {
        let h = self.sched.current().ok_or(Error::Corrupt)?;
        self.stacks.saved_sp_slot(h)
    }
}

/// A `Kernel` behind the scheduler lock, usable as a `static`.
pub struct KernelSlot<const N: usize, M: StackMemory> {
    inner: SpinLock<Option<Kernel<N, M>>>,
    /// Serialized with scheduler operations; false rejects new remote work during AP drain.
    accepting_work: AtomicBool,
}

impl<const N: usize, M: StackMemory> Default for KernelSlot<N, M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize, M: StackMemory> KernelSlot<N, M> {
    pub const fn new() -> Self {
        Self {
            inner: SpinLock::new(None),
            accepting_work: AtomicBool::new(true),
        }
    }

    /// Installs (or replaces) the kernel. Call before any thread runs; replacing
    /// a kernel with live switched-out threads would strand their stacks.
    pub fn install(&self, k: Kernel<N, M>) {
        *self.inner.lock() = Some(k);
        self.accepting_work.store(true, Ordering::Release);
    }

    pub fn is_installed(&self) -> bool {
        self.inner.lock().is_some()
    }

    /// Atomically stop accepting scheduler work if no non-idle thread is runnable.
    /// This shares the same lock as create/wake, closing the offline-vs-remote-wake race.
    pub fn begin_drain(&self) -> Result<(), ClusterError> {
        if !self.is_installed() {
            return Err(ClusterError::BadCpu);
        }
        self.with(|kernel| {
            if !self.accepting_work.load(Ordering::Acquire) {
                return Err(ClusterError::CpuDraining);
            }
            if kernel.sched().load() != 0 || kernel.sched().live_threads() != 1 {
                return Err(ClusterError::CpuBusy);
            }
            self.accepting_work.store(false, Ordering::Release);
            Ok(())
        })
    }

    /// Re-open scheduler publication after a drain was cancelled before stop delivery.
    pub fn end_drain(&self) {
        if self.is_installed() {
            self.with(|_| self.accepting_work.store(true, Ordering::Release));
        }
    }

    pub fn accepts_work(&self) -> bool {
        self.accepting_work.load(Ordering::Acquire)
    }

    /// Runs `f` with the scheduler lock held. `f` must only do bookkeeping: it
    /// must never switch contexts or block. Panics if nothing is installed.
    pub fn with<R>(&self, f: impl FnOnce(&mut Kernel<N, M>) -> R) -> R {
        let h = hooks();
        let was = h.map(|h| {
            let w = (h.irq_save)();
            (h.preempt_disable)();
            w
        });
        let r = {
            let mut g = self.inner.lock();
            match g.as_mut() {
                Some(k) => f(k),
                None => panic!("EUK: kernel not installed"),
            }
        };
        if let (Some(h), Some(w)) = (h, was) {
            (h.preempt_enable)();
            (h.irq_restore)(w);
        }
        r
    }

    /// Runs `f` with BOTH slots locked, always acquiring the lower address first so two CPUs
    /// locking the same pair in opposite roles cannot deadlock. `a` and `b` must differ.
    pub fn with_two<R>(
        a: &Self,
        b: &Self,
        f: impl FnOnce(&mut Kernel<N, M>, &mut Kernel<N, M>) -> R,
    ) -> R {
        assert!(!core::ptr::eq(a, b), "with_two on one slot");
        let h = hooks();
        let was = h.map(|h| {
            let w = (h.irq_save)();
            (h.preempt_disable)();
            w
        });
        let a_first = (a as *const Self) < (b as *const Self);
        let (first, second) = if a_first { (a, b) } else { (b, a) };
        let r = {
            let mut g1 = first.inner.lock();
            let mut g2 = second.inner.lock();
            let (ka, kb) = if a_first {
                (g1.as_mut(), g2.as_mut())
            } else {
                (g2.as_mut(), g1.as_mut())
            };
            match (ka, kb) {
                (Some(ka), Some(kb)) => f(ka, kb),
                _ => panic!("EUK: kernel not installed"),
            }
        };
        if let (Some(h), Some(w)) = (h, was) {
            (h.preempt_enable)();
            (h.irq_restore)(w);
        }
        r
    }
}

// ---------------------------------------------------------------------------------------------
// Cluster: one Kernel per CPU, cross-CPU operations
// ---------------------------------------------------------------------------------------------

/// A thread identity that names its CPU. Plain `Handle`s are only meaningful on one CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GHandle {
    pub cpu: usize,
    pub handle: Handle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClusterError {
    BadCpu,
    CpuBusy,
    CpuDraining,
    AddressSpaceMismatch,
    Kernel(Error),
}

impl From<Error> for ClusterError {
    fn from(e: Error) -> Self {
        Self::Kernel(e)
    }
}

pub struct Cluster<const N: usize, M: StackMemory, const C: usize> {
    slots: [KernelSlot<N, M>; C],
}

impl<const N: usize, M: StackMemory, const C: usize> Default for Cluster<N, M, C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize, M: StackMemory, const C: usize> Cluster<N, M, C> {
    pub const fn new() -> Self {
        Self {
            slots: [const { KernelSlot::new() }; C],
        }
    }

    pub fn slot(&self, cpu: usize) -> Option<&KernelSlot<N, M>> {
        self.slots.get(cpu)
    }

    pub fn begin_drain(&self, cpu: usize) -> Result<(), ClusterError> {
        self.slot(cpu).ok_or(ClusterError::BadCpu)?.begin_drain()
    }

    pub fn end_drain(&self, cpu: usize) {
        if let Some(slot) = self.slot(cpu) {
            slot.end_drain();
        }
    }

    /// The calling CPU's id (0 when no hooks are installed: single-CPU kernel).
    pub fn this_cpu() -> usize {
        hooks().map_or(0, |h| (h.cpu_id)())
    }

    /// The calling CPU's kernel slot.
    pub fn local(&self) -> Option<&KernelSlot<N, M>> {
        self.slot(Self::this_cpu())
    }

    pub fn install(&self, cpu: usize, k: Kernel<N, M>) -> Result<(), ClusterError> {
        self.slot(cpu)
            .ok_or(ClusterError::BadCpu)?
            .install(k.with_cpu(cpu));
        Ok(())
    }

    /// Runnable-thread load of `cpu`; `None` if it has no kernel installed.
    pub fn load(&self, cpu: usize) -> Option<usize> {
        let s = self.slot(cpu)?;
        s.is_installed().then(|| s.with(|k| k.sched().load()))
    }

    /// Number of live scheduler records, including blocked threads and idle.
    pub fn live_threads(&self, cpu: usize) -> Option<usize> {
        let s = self.slot(cpu)?;
        s.is_installed()
            .then(|| s.with(|k| k.sched().live_threads()))
    }

    /// CPU with the fewest runnable threads among those in `online_mask` (lowest id on ties).
    pub fn least_loaded(&self, online_mask: u64) -> Option<usize> {
        (0..C)
            .filter(|c| online_mask & (1 << c) != 0)
            .filter_map(|c| self.load(c).map(|l| (l, c)))
            .min()
            .map(|(_, c)| c)
    }

    pub fn create_on(&self, cpu: usize, p: ThreadParams) -> Result<GHandle, ClusterError> {
        let s = self.slot(cpu).ok_or(ClusterError::BadCpu)?;
        let handle = s.with(|k| {
            if !s.accepting_work.load(Ordering::Acquire) {
                return Err(ClusterError::CpuDraining);
            }
            Ok(k.create(p)?)
        })?;
        Ok(GHandle { cpu, handle })
    }

    /// Creates a thread on a specific CPU while preserving its process address-space identity.
    /// The target CPU's scheduler lock protects both stack allocation and thread-table insertion.
    pub fn create_in_space_on(
        &self,
        cpu: usize,
        p: ThreadParams,
        address_space: AddressSpaceId,
    ) -> Result<GHandle, ClusterError> {
        let s = self.slot(cpu).ok_or(ClusterError::BadCpu)?;
        let handle = s.with(|k| {
            if !s.accepting_work.load(Ordering::Acquire) {
                return Err(ClusterError::CpuDraining);
            }
            Ok(k.create_in_space(p, address_space)?)
        })?;
        Ok(GHandle { cpu, handle })
    }

    /// Resolve the address-space identity recorded in the owning CPU's live thread table.
    /// This is used by process-aware adapters to reject stale or mismatched remote handles
    /// before issuing a wake or other cross-CPU operation.
    pub fn address_space_of(&self, thread: GHandle) -> Result<AddressSpaceId, ClusterError> {
        let slot = self.slot(thread.cpu).ok_or(ClusterError::BadCpu)?;
        if !slot.is_installed() {
            return Err(ClusterError::BadCpu);
        }
        Ok(slot.with(|kernel| kernel.address_space_of(thread.handle))?)
    }

    /// Wakes a thread on whichever CPU owns it. Safe from any CPU or interrupt context. If the
    /// target runs on another CPU that CPU is kicked so an idle one notices the new work.
    pub fn wake(&self, g: GHandle) -> Result<WakeOutcome, ClusterError> {
        let s = self.slot(g.cpu).ok_or(ClusterError::BadCpu)?;
        let out = s.with(|k| {
            if !s.accepting_work.load(Ordering::Acquire) {
                return Err(ClusterError::CpuDraining);
            }
            Ok(k.sched_mut().wake(g.handle).map_err(Error::from)?)
        })?;
        if out == WakeOutcome::Woken && g.cpu != Self::this_cpu() {
            if let Some(h) = hooks() {
                (h.kick_cpu)(g.cpu);
            }
        }
        Ok(out)
    }

    /// Atomically validate a process thread's address-space identity and wake it under the
    /// owning CPU's scheduler lock. This prevents a stale/reused handle from passing a separate
    /// identity check and then waking a different thread.
    pub fn wake_in_space(
        &self,
        thread: GHandle,
        expected: AddressSpaceId,
    ) -> Result<WakeOutcome, ClusterError> {
        let slot = self.slot(thread.cpu).ok_or(ClusterError::BadCpu)?;
        if !slot.is_installed() {
            return Err(ClusterError::BadCpu);
        }
        let outcome = slot.with(|kernel| {
            if !slot.accepting_work.load(Ordering::Acquire) {
                return Err(ClusterError::CpuDraining);
            }
            let actual = kernel.address_space_of(thread.handle)?;
            if actual != expected {
                return Err(ClusterError::AddressSpaceMismatch);
            }
            kernel
                .sched_mut()
                .wake(thread.handle)
                .map_err(Error::from)
                .map_err(ClusterError::from)
        })?;
        if outcome == WakeOutcome::Woken && thread.cpu != Self::this_cpu() {
            if let Some(h) = hooks() {
                (h.kick_cpu)(thread.cpu);
            }
        }
        Ok(outcome)
    }

    /// Moves one never-run Ready thread from `from` to `to`, atomically with respect to both
    /// CPUs' schedulers (both locks held, lower address first). The thread gets a new handle on
    /// `to`. If `to` cannot take it the thread is recreated on `from` (its slot is still free:
    /// we hold the lock), so it is never lost. `Ok(None)` means nothing was movable.
    pub fn migrate_unstarted(
        &self,
        from: usize,
        to: usize,
    ) -> Result<Option<GHandle>, ClusterError> {
        self.migrate_unstarted_handle(from, to, None)
    }

    /// Move a specific never-run thread, preserving its exact process-to-thread ownership.
    /// Returns Ok(None) when the supplied handle is stale, started, running, or idle.
    pub fn migrate_unstarted_handle(
        &self,
        from: usize,
        to: usize,
        source: Option<Handle>,
    ) -> Result<Option<GHandle>, ClusterError> {
        if from == to {
            return Err(ClusterError::BadCpu);
        }
        let a = self.slot(from).ok_or(ClusterError::BadCpu)?;
        let b = self.slot(to).ok_or(ClusterError::BadCpu)?;
        let moved =
            KernelSlot::with_two(a, b, |src, dst| -> Result<Option<Handle>, ClusterError> {
                if !b.accepting_work.load(Ordering::Acquire) {
                    return Err(ClusterError::CpuDraining);
                }
                let candidate = match source {
                    Some(handle) => src.sched().thread(handle).ok().and_then(|thread| {
                        (thread.state() == crate::thread::State::Ready
                            && thread.dispatches() == 0
                            && !thread.on_cpu()
                            && !thread.is_idle())
                        .then_some(handle)
                    }),
                    None => src.sched().find_unstarted(),
                };
                let Some(h) = candidate else {
                    return Ok(None);
                };
                // Read the complete creation record before changing the source. In particular, if
                // the destination has no capacity or its stack allocation fails, the original
                // source handle and its address-space binding remain untouched.
                let thread = src.sched().thread(h).map_err(Error::from)?;
                let (entry, arg) = thread.entry();
                let priority = thread.priority();
                let address_space = thread.address_space();
                let params = ThreadParams {
                    entry: entry as u64,
                    arg: arg as u64,
                    priority,
                };

                // Reserve the destination first while both CPU scheduler locks are held. It cannot
                // run until the locks are released, so the source remains the sole runnable copy.
                let nh = dst.create_in_space(params, address_space)?;
                if let Err(error) = src.sched_mut().take_unstarted(h).map_err(Error::from) {
                    // The source is still intact. Retire the unpublished destination reservation.
                    let _ = dst.sched_mut().kill(nh, -1);
                    dst.destroy(nh)?;
                    return Err(error.into());
                }
                if let Err(error) = src.destroy(h) {
                    // Source teardown failed after termination; do not leave two runnable copies.
                    let _ = dst.sched_mut().kill(nh, -1);
                    dst.destroy(nh)?;
                    return Err(error.into());
                }
                Ok(Some(nh))
            })?;
        if let Some(handle) = moved {
            if let Some(h) = hooks() {
                (h.kick_cpu)(to);
            }
            return Ok(Some(GHandle { cpu: to, handle }));
        }
        Ok(None)
    }

    /// One balancing step: if the busiest CPU has at least two more runnable threads than the
    /// idlest and has an unstarted one, move it. Returns whether a thread moved.
    pub fn rebalance(&self, online_mask: u64) -> Result<bool, ClusterError> {
        let loads: [Option<usize>; C] = core::array::from_fn(|c| {
            if online_mask & (1 << c) != 0 {
                self.load(c)
            } else {
                None
            }
        });
        let busiest = (0..C).filter_map(|c| loads[c].map(|l| (l, c))).max();
        let idlest = (0..C).filter_map(|c| loads[c].map(|l| (l, c))).min();
        match (busiest, idlest) {
            (Some((hi, from)), Some((lo, to))) if from != to && hi >= lo + 2 => {
                Ok(self.migrate_unstarted(from, to)?.is_some())
            }
            _ => Ok(false),
        }
    }
}

#[cfg(target_arch = "x86_64")]
pub use real::*;

#[cfg(target_arch = "x86_64")]
mod real {
    use super::*;
    use crate::switch;

    /// Switches to the thread the scheduler selects, if different from the
    /// current one. Returns when this context is resumed (immediately if no
    /// switch was needed).
    ///
    /// # Safety
    /// - Interrupts are disabled and stay disabled until this returns.
    /// - `slot` is not moved or dropped while any thread is switched out (use a
    ///   `static`), and every thread was created through this same `slot`.
    /// - The trampoline hooks are installed and complete the switch via `slot`.
    /// - Single CPU only. The caller holds no spinlock.
    pub unsafe fn reschedule<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
    ) -> Result<(), Error> {
        let plan = slot.with(|k| k.plan_switch())?;
        if let Some(p) = plan {
            if let Some(hk) = hooks() {
                (hk.switch_thread)(p.next, p.next_stack_top, p.next_address_space);
            }
            // Eager FPU switch while IF=0 and before leaving this stack: the incoming thread's
            // registers are loaded, the outgoing thread's are saved in its own area.
            if let Some(hk) = hooks() {
                // SAFETY: both areas belong to the pinned, locked-then-released `Kernel`; the
                // outgoing thread is still on this CPU so nobody else touches its area.
                unsafe { (hk.fpu_switch)(p.prev_fpu, p.next_fpu) };
            }
            // SAFETY: the plan's slot points into the pinned `Kernel` and the
            // next stack pointer comes from `KThreadStacks` for a live, off-CPU
            // thread; the remaining conditions are this function's contract.
            unsafe { switch::switch_context(p.prev_sp_slot, p.next_sp) };
            // Running on the resumed thread's stack: finish the bookkeeping.
            let previous = slot.with(|k| k.complete_switch_prev())?;
            if let Some(hk) = hooks() {
                (hk.switch_complete)(previous);
            }
        }
        Ok(())
    }

    /// Voluntary yield: the caller stays Ready and runs again later.
    ///
    /// # Safety
    /// See `reschedule`.
    pub unsafe fn yield_now<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
    ) -> Result<(), Error> {
        // SAFETY: forwarded.
        unsafe { reschedule(slot) }
    }

    /// Reschedules if a timer tick, wake-up or reschedule IPI requested it. Returns whether a
    /// reschedule was performed. This is the preemption point: threads reach it from
    /// `preempt::enable`-style call sites and from the idle loop.
    ///
    /// # Safety
    /// See `reschedule`.
    pub unsafe fn preempt_point<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
    ) -> Result<bool, Error> {
        let flagged = hooks().is_some_and(|h| (h.take_resched)());
        if flagged || slot.with(|k| k.sched().need_resched()) {
            // SAFETY: forwarded.
            unsafe { reschedule(slot) }?;
            return Ok(true);
        }
        Ok(false)
    }

    /// `reschedule` for thread context: masks interrupts for the whole plan/switch/complete
    /// window and restores the caller's interrupt state when this context resumes.
    ///
    /// # Safety
    /// As `reschedule`, except the caller need not have interrupts disabled.
    pub unsafe fn reschedule_irqsafe<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
    ) -> Result<(), Error> {
        let was = hooks().map(|h| (h.irq_save)());
        // SAFETY: IF is now clear (when hooks exist); the rest is the caller's contract.
        let r = unsafe { reschedule(slot) };
        if let (Some(h), Some(w)) = (hooks(), was) {
            (h.irq_restore)(w);
        }
        r
    }

    /// `preempt_point` for thread context (masks interrupts around the switch).
    ///
    /// # Safety
    /// As `preempt_point`, except the caller need not have interrupts disabled.
    pub unsafe fn preempt_point_irqsafe<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
    ) -> Result<bool, Error> {
        let was = hooks().map(|h| (h.irq_save)());
        // SAFETY: as above.
        let r = unsafe { preempt_point(slot) };
        if let (Some(h), Some(w)) = (hooks(), was) {
            (h.irq_restore)(w);
        }
        r
    }

    /// Blocks the current thread until `wake`. If a wake-up already arrived the
    /// call returns without blocking.
    ///
    /// # Safety
    /// See `reschedule`.
    pub unsafe fn block_current<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
        reason: BlockReason,
    ) -> Result<BlockOutcome, Error> {
        let out = slot.with(|k| k.sched_mut().block_current(reason))?;
        if out == BlockOutcome::Blocked {
            // SAFETY: forwarded.
            unsafe { reschedule(slot) }?;
        }
        Ok(out)
    }

    /// Blocks the current thread for at most `ticks`, preserving a pending event wake.
    /// Timer expiry resumes it with WakeReason::Timeout.
    ///
    /// # Safety
    /// See `reschedule`.
    pub unsafe fn block_current_until<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
        reason: BlockReason,
        ticks: u64,
    ) -> Result<BlockOutcome, Error> {
        let out = slot.with(|k| k.sched_mut().block_current_until(reason, ticks))?;
        if out == BlockOutcome::Blocked {
            // SAFETY: forwarded.
            unsafe { reschedule(slot) }?;
        }
        Ok(out)
    }
    /// Block until an absolute scheduler deadline. The deadline is checked under
    /// the scheduler lock, so time spent between caller inspection and block entry
    /// cannot extend an IPC timeout.
    ///
    /// # Safety
    /// See `reschedule`.
    pub unsafe fn block_current_until_deadline<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
        reason: BlockReason,
        deadline: u64,
    ) -> Result<BlockOutcome, Error> {
        let out = slot.with(|kernel| {
            kernel
                .sched_mut()
                .block_current_until_deadline(reason, deadline)
        })?;
        if out == BlockOutcome::Blocked {
            // SAFETY: forwarded.
            unsafe { reschedule(slot) }?;
        }
        Ok(out)
    }

    /// Sleeps for `ticks` (never wakes early). Zero ticks yields instead.
    ///
    /// # Safety
    /// See `reschedule`.
    pub unsafe fn sleep_current<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
        ticks: u64,
    ) -> Result<SleepOutcome, Error> {
        let out = slot.with(|k| k.sched_mut().sleep_current(ticks))?;
        // SAFETY: forwarded.
        unsafe { reschedule(slot) }?;
        Ok(out)
    }

    /// Blocks until `target` terminates (returns at once if it already has).
    ///
    /// # Safety
    /// See `reschedule`.
    pub unsafe fn join_wait<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
        target: Handle,
    ) -> Result<BlockOutcome, Error> {
        let out = slot.with(|k| k.sched_mut().join_wait(target))?;
        if out == BlockOutcome::Blocked {
            // SAFETY: forwarded.
            unsafe { reschedule(slot) }?;
        }
        Ok(out)
    }

    /// Wakes a blocked or sleeping thread. Bookkeeping only; the caller decides
    /// whether to `preempt_point` afterwards.
    pub fn wake<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
        h: Handle,
    ) -> Result<WakeOutcome, Error> {
        Ok(slot.with(|k| k.sched_mut().wake(h))?)
    }

    /// Explicitly cancel a blocked or sleeping thread through the canonical scheduler.
    /// This is bookkeeping only; the caller decides whether to `preempt_point` afterwards.
    pub fn cancel<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
        h: Handle,
    ) -> Result<WakeOutcome, Error> {
        Ok(slot.with(|k| k.sched_mut().cancel(h))?)
    }

    /// Terminate a non-current thread through the canonical scheduler.
    /// This is bookkeeping only; the caller must defer stack/identity reaping until
    /// the target is confirmed off-CPU by the scheduler lifecycle query.
    pub fn kill<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
        h: Handle,
        status: i32,
    ) -> Result<(), Error> {
        Ok(slot.with(|k| k.sched_mut().kill(h, status))?)
    }

    /// Timer tick bookkeeping (time, sleepers, accounting). Returns whether a
    /// reschedule is requested; it never switches.
    pub fn tick<const N: usize, M: StackMemory>(slot: &KernelSlot<N, M>) -> bool {
        let want = slot.with(|k| k.sched_mut().tick());
        if want {
            if let Some(h) = hooks() {
                (h.set_resched)();
            }
        }
        want
    }

    /// The current thread exits with `status` and never runs again.
    /// `after_terminate` runs under the lock once the thread is `Terminated` but
    /// still executing on its own stack; it is where a caller can observe that
    /// reclamation is refused at this point.
    ///
    /// Idle threads cannot exit: `terminate_current` rejects them and this
    /// function then panics instead of entering the ordinary exit path.
    ///
    /// # Safety
    /// See `reschedule`.
    pub unsafe fn exit_current_with<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
        status: i32,
        after_terminate: impl FnOnce(&mut Kernel<N, M>),
    ) -> ! {
        let ok = slot.with(|k| {
            let r = k.sched_mut().terminate_current(status);
            if r.is_ok() {
                after_terminate(k);
            }
            r.is_ok()
        });
        if !ok {
            panic!("EUK: exit of a thread that cannot exit (idle or not running)");
        }
        // SAFETY: forwarded. This context is Terminated and never resumed.
        let _ = unsafe { reschedule(slot) };
        panic!("EUK: terminated thread was resumed or nothing is runnable");
    }

    /// `exit_current_with` with nothing to observe.
    ///
    /// # Safety
    /// See `reschedule`.
    pub unsafe fn exit_current<const N: usize, M: StackMemory>(
        slot: &KernelSlot<N, M>,
        status: i32,
    ) -> ! {
        // SAFETY: forwarded.
        unsafe { exit_current_with(slot, status, |_| {}) }
    }

    /// Host-test helper: suspend the current thread and resume the bootstrap
    /// context that made the first `reschedule`.
    ///
    /// # Safety
    /// See `reschedule`; additionally the bootstrap context must be suspended
    /// inside its first `reschedule`.
    #[cfg(test)]
    pub(crate) unsafe fn leave_to_boot<const N: usize, M: StackMemory>(slot: &KernelSlot<N, M>) {
        let (slot_ptr, boot) = slot.with(|k| (k.current_sp_slot().unwrap(), k.boot_sp()));
        assert_ne!(boot, 0, "no bootstrap context to return to");
        // SAFETY: slot_ptr is this thread's slot; boot is the suspended bootstrap sp.
        unsafe { switch::switch_context(slot_ptr, boot) };
    }
}

#[cfg(test)]
mod tests {
    //! Model tests: the plan/complete protocol is driven by a simulated
    //! architecture layer (no assembly runs here). The `real_tests` module below
    //! executes the actual context switch on the x86-64 host.
    use super::*;
    use crate::kstack::GUARD_BYTES;
    use crate::kthread::MemError;
    use crate::thread::{self, Priority};
    use std::prelude::v1::*;
    use std::vec;

    const BASE: u64 = 0x20_0000;
    const STACK: u64 = 16 * 1024;
    const SLOT: u64 = STACK + GUARD_BYTES;
    const TEXT: (u64, u64) = (0x10_0000, 0x11_0000);
    const TRAMP: u64 = 0x10_0100;
    const ENTRY: u64 = 0x10_2000;

    struct FakeMem {
        data: Vec<u8>,
    }
    impl StackMemory for FakeMem {
        fn write(&mut self, addr: u64, d: &[u8]) -> Result<(), MemError> {
            let s = addr.checked_sub(BASE).ok_or(MemError)? as usize;
            let e = s.checked_add(d.len()).ok_or(MemError)?;
            self.data.get_mut(s..e).ok_or(MemError)?.copy_from_slice(d);
            Ok(())
        }
        fn zero(&mut self, addr: u64, len: u64) -> Result<(), MemError> {
            let s = addr.checked_sub(BASE).ok_or(MemError)? as usize;
            let e = s.checked_add(len as usize).ok_or(MemError)?;
            self.data.get_mut(s..e).ok_or(MemError)?.fill(0);
            Ok(())
        }
    }

    type Kn = Kernel<8, FakeMem>;

    fn kernel() -> Kn {
        let slots = 8u64;
        let pool = StackPool::new(BASE, slots * SLOT, STACK, 1 << 30).unwrap();
        let cfg = Config {
            text_start: TEXT.0,
            text_end: TEXT.1,
            trampoline: TRAMP,
        };
        let mem = FakeMem {
            data: vec![0xAA; (slots * SLOT) as usize],
        };
        Kernel::new(cfg, pool, mem).unwrap()
    }

    fn params(prio: u8) -> ThreadParams {
        ThreadParams {
            entry: ENTRY,
            arg: 0,
            priority: Priority::new(prio).unwrap(),
        }
    }

    /// The simulated architecture layer: plan, "switch", complete.
    fn sim_switch(k: &mut Kn) -> bool {
        match k.plan_switch().unwrap() {
            Some(_) => {
                k.complete_switch().unwrap();
                true
            }
            None => false,
        }
    }

    fn two_threads() -> (Kn, Handle, Handle, Handle) {
        let mut k = kernel();
        let idle = k.create_idle(ENTRY, 0).unwrap();
        let a = k.create(params(4)).unwrap();
        let b = k.create(params(4)).unwrap();
        (k, idle, a, b)
    }

    #[test]
    fn switch_plan_carries_the_incoming_threads_canonical_address_space() {
        let mut k = kernel();
        k.create_idle(ENTRY, 0).unwrap();
        let user = k.create_in_space(params(4), 19).unwrap();
        let plan = k.plan_switch().unwrap().unwrap();
        assert_eq!(plan.next, user);
        assert_eq!(plan.next_address_space, 19);
        k.complete_switch().unwrap();
        k.sched().check_invariants().unwrap();
    }

    #[test]
    fn first_dispatch_saves_into_the_bootstrap_slot_and_loads_the_new_frame() {
        let (mut k, _idle, a, _b) = two_threads();
        let plan = k.plan_switch().unwrap().unwrap();
        assert_eq!(plan.prev_sp_slot, core::ptr::addr_of_mut!(k.boot_sp));
        assert_eq!(plan.next_sp, k.stacks().saved_sp(a).unwrap());
        assert!(!k.switch_pending(), "no outgoing thread to complete");
        assert_eq!(k.sched().current(), Some(a));
        assert_eq!(k.sched().thread(a).unwrap().state(), State::Running);
        k.complete_switch().unwrap();
        k.check_accounting().unwrap();
        k.sched().check_invariants().unwrap();
    }

    #[test]
    fn plan_points_at_the_outgoing_slot_and_incoming_saved_sp() {
        let (mut k, _idle, a, b) = two_threads();
        sim_switch(&mut k); // boot -> a
        let plan = k.plan_switch().unwrap().unwrap(); // a yields, b next
        assert_eq!(plan.prev_sp_slot, k.stacks.saved_sp_slot(a).unwrap());
        assert_eq!(plan.next_sp, k.stacks().saved_sp(b).unwrap());
        assert!(k.switch_pending());
        assert!(
            k.sched().thread(a).unwrap().on_cpu(),
            "outgoing thread stays on_cpu until the switch is complete"
        );
        assert_eq!(k.sched().thread(a).unwrap().state(), State::Ready);
        k.complete_switch().unwrap();
        assert!(!k.sched().thread(a).unwrap().on_cpu());
        assert!(!k.switch_pending());
    }

    #[test]
    fn planning_again_before_completion_is_refused_and_changes_nothing() {
        let (mut k, _idle, a, b) = two_threads();
        sim_switch(&mut k);
        k.plan_switch().unwrap().unwrap();
        let (cur, n) = (k.sched().current(), k.switch_count());
        assert_eq!(k.plan_switch(), Err(Error::SwitchInProgress));
        assert_eq!((k.sched().current(), k.switch_count()), (cur, n));
        assert_eq!(cur, Some(b));
        k.complete_switch().unwrap();
        assert_eq!(k.sched().thread(a).unwrap().state(), State::Ready);
        k.sched().check_invariants().unwrap();
    }

    #[test]
    fn yielding_the_only_runnable_thread_needs_no_switch() {
        let mut k = kernel();
        k.create_idle(ENTRY, 0).unwrap();
        let a = k.create(params(4)).unwrap();
        assert!(sim_switch(&mut k));
        let n = k.switch_count();
        for _ in 0..10 {
            assert!(
                !sim_switch(&mut k),
                "idle (level 0) never beats a ready worker"
            );
        }
        assert_eq!((k.switch_count(), k.sched().current()), (n, Some(a)));
        assert!(!k.switch_pending());
        k.sched().check_invariants().unwrap();
    }

    #[test]
    fn idle_runs_when_nothing_else_is_runnable_and_yields_back() {
        let (mut k, idle, a, b) = two_threads();
        sim_switch(&mut k); // a
        k.sched_mut().block_current(BlockReason::Event(1)).unwrap();
        sim_switch(&mut k); // b
        k.sched_mut().block_current(BlockReason::Event(2)).unwrap();
        sim_switch(&mut k);
        assert_eq!(k.sched().current(), Some(idle));
        k.sched_mut().wake(a).unwrap();
        assert!(k.sched_mut().tick(), "worker ready: idle must reschedule");
        assert!(sim_switch(&mut k));
        assert_eq!(k.sched().current(), Some(a));
        assert_eq!(k.sched().thread(b).unwrap().state(), State::Blocked);
        k.check_accounting().unwrap();
    }

    #[test]
    fn terminated_stack_is_reclaimed_only_after_the_switch_completes() {
        let (mut k, _idle, a, b) = two_threads();
        sim_switch(&mut k); // a runs
        k.sched_mut().terminate_current(5).unwrap();
        let on_cpu = Err(Error::Thread(thread::Error::StillOnCpu));
        assert_eq!(k.destroy(a), on_cpu, "terminated, still executing");
        let plan = k.plan_switch().unwrap().unwrap();
        assert_eq!(plan.next_sp, k.stacks().saved_sp(b).unwrap());
        assert_eq!(k.destroy(a), on_cpu, "planned, not yet switched");
        assert_eq!(
            k.reap_terminated(|_, _| panic!("must skip a thread on its stack")),
            0
        );
        assert_eq!(k.stacks().stacks_in_use(), 3);
        k.complete_switch().unwrap();
        let mut seen = Vec::new();
        assert_eq!(k.reap_terminated(|id, st| seen.push((id, st))), 1);
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].1, 5);
        assert_eq!(k.stacks().stacks_in_use(), 2);
        assert_eq!(k.destroy(a), Err(Error::Thread(thread::Error::Stale)));
        k.check_accounting().unwrap();
        k.sched().check_invariants().unwrap();
    }

    #[test]
    fn reap_terminated_reports_every_dead_thread_once() {
        let (mut k, _idle, a, b) = two_threads();
        k.sched_mut().kill(a, 1).unwrap();
        k.sched_mut().kill(b, 2).unwrap();
        let mut seen = Vec::new();
        assert_eq!(k.reap_terminated(|id, st| seen.push((id.0, st))), 2);
        seen.sort();
        assert_eq!(seen, vec![(2, 1), (3, 2)]);
        assert_eq!(k.reap_terminated(|_, _| panic!("nothing left")), 0);
        assert_eq!(k.stacks().stacks_in_use(), 1, "only the idle stack remains");
    }

    #[test]
    fn creation_failures_leave_scheduler_and_pool_untouched() {
        let mut k = kernel();
        k.create_idle(ENTRY, 0).unwrap();
        let before = (k.sched().live_threads(), k.stacks().stacks_in_use());
        let bad = ThreadParams {
            entry: 0,
            ..params(3)
        };
        assert_eq!(k.create(bad), Err(Error::BadEntry));
        assert_eq!(
            k.create(ThreadParams {
                priority: Priority::IDLE,
                ..params(3)
            }),
            Err(Error::Thread(thread::Error::BadPriority))
        );
        assert_eq!(
            k.create_idle(ENTRY, 0),
            Err(Error::Thread(thread::Error::IdleExists))
        );
        assert_eq!(
            (k.sched().live_threads(), k.stacks().stacks_in_use()),
            before
        );
        k.check_accounting().unwrap();
    }

    #[test]
    fn kernel_slot_requires_installation() {
        let slot: KernelSlot<8, FakeMem> = KernelSlot::new();
        assert!(!slot.is_installed());
        slot.install(kernel());
        assert!(slot.is_installed());
        let live = slot.with(|k| {
            k.create_idle(ENTRY, 0).unwrap();
            k.sched().live_threads()
        });
        assert_eq!(live, 1);
    }

    #[test]
    fn cluster_drain_serializes_new_work_and_can_be_cancelled() {
        let cluster: Cluster<8, FakeMem, 2> = Cluster::new();
        cluster.install(0, kernel()).unwrap();
        cluster.install(1, kernel()).unwrap();
        cluster
            .slot(1)
            .unwrap()
            .with(|k| k.create_idle(ENTRY, 0).unwrap());

        assert_eq!(cluster.begin_drain(1), Ok(()));
        assert!(!cluster.slot(1).unwrap().accepts_work());
        assert_eq!(
            cluster.create_on(1, params(4)),
            Err(ClusterError::CpuDraining)
        );
        assert_eq!(
            cluster.create_in_space_on(1, params(4), 77),
            Err(ClusterError::CpuDraining)
        );

        cluster.end_drain(1);
        assert!(cluster.slot(1).unwrap().accepts_work());
        assert!(cluster.create_on(1, params(4)).is_ok());
    }

    #[test]
    fn cluster_drain_refuses_blocked_threads_even_when_runnable_load_is_zero() {
        let cluster: Cluster<8, FakeMem, 2> = Cluster::new();
        cluster.install(0, kernel()).unwrap();
        cluster.install(1, kernel()).unwrap();
        cluster.slot(1).unwrap().with(|k| {
            k.create_idle(ENTRY, 0).unwrap();
            let worker = k.create(params(4)).unwrap();
            k.plan_switch().unwrap();
            k.complete_switch().unwrap();
            assert_eq!(k.sched().current(), Some(worker));
            k.sched_mut()
                .block_current(crate::thread::BlockReason::Event(9))
                .unwrap();
        });
        assert_eq!(cluster.load(1), Some(0));
        assert_eq!(cluster.live_threads(1), Some(2));
        assert_eq!(cluster.begin_drain(1), Err(ClusterError::CpuBusy));
        assert!(cluster.slot(1).unwrap().accepts_work());
    }

    #[test]
    fn cluster_drain_refuses_a_cpu_with_runnable_work() {
        let cluster: Cluster<8, FakeMem, 2> = Cluster::new();
        cluster.install(0, kernel()).unwrap();
        cluster.install(1, kernel()).unwrap();
        cluster.slot(1).unwrap().with(|k| {
            k.create_idle(ENTRY, 0).unwrap();
            k.create(params(4)).unwrap();
        });
        assert_eq!(cluster.begin_drain(1), Err(ClusterError::CpuBusy));
        assert!(cluster.slot(1).unwrap().accepts_work());
    }

    #[test]
    #[should_panic(expected = "kernel not installed")]
    fn kernel_slot_panics_if_used_before_install() {
        let slot: KernelSlot<8, FakeMem> = KernelSlot::new();
        slot.with(|_| ());
    }

    /// Random operation sequences through the full plan/complete protocol with
    /// scheduler invariants and stack accounting checked after every step.
    fn random_run(seed: u64, steps: usize) {
        let mut k = kernel();
        k.create_idle(ENTRY, 0).unwrap();
        sim_switch(&mut k);
        let mut hs: Vec<Handle> = Vec::new();
        let mut x = seed;
        for _ in 0..steps {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let pick = if hs.is_empty() {
                None
            } else {
                Some(hs[(x >> 16) as usize % hs.len()])
            };
            let r: Result<(), Error> = match x % 12 {
                0 | 1 => k.create(params(1 + (x >> 8) as u8 % 7)).map(|h| hs.push(h)),
                2 => k
                    .sched_mut()
                    .block_current(BlockReason::Event(1))
                    .map(|_| ())
                    .map_err(Error::from),
                3 => k
                    .sched_mut()
                    .sleep_current((x >> 8) % 20)
                    .map(|_| ())
                    .map_err(Error::from),
                4 => pick.map_or(Ok(()), |h| {
                    k.sched_mut().wake(h).map(|_| ()).map_err(Error::from)
                }),
                5 => pick.map_or(Ok(()), |h| k.sched_mut().kill(h, 1).map_err(Error::from)),
                6 => k.sched_mut().terminate_current(2).map_err(Error::from),
                7 => pick.map_or(Ok(()), |h| k.destroy(h).map(|_| ())),
                8 => {
                    k.reap_terminated(|_, _| {});
                    Ok(())
                }
                9 => {
                    k.sched_mut().tick();
                    Ok(())
                }
                _ => {
                    // Switch point: plan then complete, the quiescent boundary.
                    sim_switch(&mut k);
                    k.sched().check_invariants().unwrap();
                    Ok(())
                }
            };
            if let Err(e) = r {
                assert!(
                    !matches!(
                        e,
                        Error::Corrupt
                            | Error::SwitchInProgress
                            | Error::Thread(thread::Error::Corrupt)
                    ),
                    "internal error {e:?}"
                );
            }
            k.check_accounting().unwrap();
        }
    }

    #[test]
    fn random_dispatch_sequences_keep_scheduler_and_stacks_consistent() {
        for seed in [3u64, 99, 0xfeed_beef, 0x0123_4567_89ab_cdef] {
            random_run(seed, 40_000);
        }
    }
}

#[cfg(all(test, target_arch = "x86_64"))]
mod real_tests {
    //! Scenarios that EXECUTE the real context-switch assembly on the x86-64
    //! host: every thread runs on its own host-allocated stack and the
    //! scheduler really switches between them (cooperatively; the "timer" is a
    //! software tick from the idle thread). This is NOT a bare-metal or emulator
    //! test and does not cover privilege levels, interrupts or the kernel image.
    use super::*;
    use crate::kstack::GUARD_BYTES;
    use crate::kthread::MemError;
    use crate::switch::{self, HOST_SWITCH_LOCK};
    use crate::thread::{self, Priority, WakeReason};
    use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::prelude::v1::*;
    use std::sync::{Mutex, MutexGuard};
    use std::{format, vec};

    struct HostMem {
        lo: usize,
        hi: usize,
    }
    impl HostMem {
        fn span(&self, addr: u64, len: usize) -> Result<usize, MemError> {
            let a = addr as usize;
            let e = a.checked_add(len).ok_or(MemError)?;
            if a < self.lo || e > self.hi {
                return Err(MemError);
            }
            Ok(a)
        }
    }
    impl StackMemory for HostMem {
        fn write(&mut self, addr: u64, d: &[u8]) -> Result<(), MemError> {
            let a = self.span(addr, d.len())?;
            // SAFETY: [a, a+len) is inside the leaked host buffer [lo, hi).
            unsafe { core::ptr::copy_nonoverlapping(d.as_ptr(), a as *mut u8, d.len()) };
            Ok(())
        }
        fn zero(&mut self, addr: u64, len: u64) -> Result<(), MemError> {
            let a = self.span(addr, len as usize)?;
            // SAFETY: as above.
            unsafe { core::ptr::write_bytes(a as *mut u8, 0, len as usize) };
            Ok(())
        }
    }

    static K: KernelSlot<8, HostMem> = KernelSlot::new();
    static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static STATUSES: Mutex<Vec<(u64, i32)>> = Mutex::new(Vec::new());
    static SELF_DESTROY: Mutex<Vec<Result<i32, Error>>> = Mutex::new(Vec::new());
    static HANDLES: Mutex<Vec<Handle>> = Mutex::new(Vec::new());
    static OFF_STACK: AtomicBool = AtomicBool::new(false);
    static TIMED_OUT: AtomicBool = AtomicBool::new(false);
    static IDLE_ITERS: AtomicU64 = AtomicU64::new(0);
    static MISC: AtomicU64 = AtomicU64::new(0);
    static MISC2: AtomicU64 = AtomicU64::new(0);

    const SLOTS: u64 = 6;
    const STACK: u64 = 64 * 1024;

    extern "sysv64" fn first_run() {
        K.with(|k| k.complete_switch().expect("complete_switch"));
    }

    extern "sysv64" fn exit_hook(status: i32) -> ! {
        // SAFETY: single-threaded cooperative host scenario; hooks installed;
        // K is a static.
        unsafe {
            exit_current_with(&K, status, |k| {
                let me = k.sched().current().unwrap();
                SELF_DESTROY.lock().unwrap().push(k.destroy(me));
            })
        }
    }

    fn setup() -> MutexGuard<'static, ()> {
        let g = HOST_SWITCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let total = (SLOTS * (STACK + GUARD_BYTES)) as usize;
        let buf: &'static mut [u8] = Box::leak(vec![0u8; total + 4096].into_boxed_slice());
        let base = (buf.as_ptr() as usize + 4095) & !4095;
        let pool = StackPool::new(base as u64, total as u64, STACK, 1 << 47).unwrap();
        let cfg = Config {
            text_start: 0x1000,
            text_end: 0x7fff_ffff_f000,
            trampoline: switch::trampoline_address(),
        };
        let mem = HostMem {
            lo: base,
            hi: base + total,
        };
        K.install(Kernel::new(cfg, pool, mem).unwrap());
        LOG.lock().unwrap().clear();
        STATUSES.lock().unwrap().clear();
        SELF_DESTROY.lock().unwrap().clear();
        HANDLES.lock().unwrap().clear();
        for a in [&IDLE_ITERS, &MISC, &MISC2] {
            a.store(0, Ordering::SeqCst);
        }
        OFF_STACK.store(false, Ordering::SeqCst);
        TIMED_OUT.store(false, Ordering::SeqCst);
        switch::install_hooks(first_run, exit_hook);
        g
    }

    fn log(s: impl Into<String>) {
        LOG.lock().unwrap().push(s.into());
    }
    fn logged() -> Vec<String> {
        LOG.lock().unwrap().clone()
    }
    fn fp(f: extern "sysv64" fn(u64) -> i32) -> u64 {
        f as *const () as usize as u64
    }
    fn spawn(f: extern "sysv64" fn(u64) -> i32, arg: u64, prio: u8) -> Handle {
        K.with(|k| {
            k.create(ThreadParams {
                entry: fp(f),
                arg,
                priority: Priority::new(prio).unwrap(),
            })
            .unwrap()
        })
    }
    fn idle_with(f: extern "sysv64" fn(u64) -> i32) {
        K.with(|k| k.create_idle(fp(f), 0).unwrap());
    }
    /// Verifies the running thread's locals live inside its own owned stack.
    fn check_on_own_stack() {
        let marker = 0u8;
        let addr = &marker as *const u8 as u64;
        let ok = K.with(|k| {
            let me = k.sched().current().unwrap();
            let st = k.stacks().stack(me).unwrap();
            st.base() <= addr && addr < st.top()
        });
        if !ok {
            OFF_STACK.store(true, Ordering::SeqCst);
        }
    }
    fn reap(k: &mut Kernel<8, HostMem>) {
        k.reap_terminated(|id, st| STATUSES.lock().unwrap().push((id.0, st)));
    }
    fn finish_guard() {
        if IDLE_ITERS.fetch_add(1, Ordering::SeqCst) > 200_000 {
            TIMED_OUT.store(true, Ordering::SeqCst);
            // SAFETY: idle context, bootstrap suspended in `start`.
            unsafe { leave_to_boot(&K) };
        }
    }
    /// Default idle: reap, stop when only the idle thread is left, else tick+yield.
    extern "sysv64" fn idle(_: u64) -> i32 {
        loop {
            let live = K.with(|k| {
                reap(k);
                k.sched().live_threads()
            });
            if live == 1 {
                // SAFETY: see finish_guard.
                unsafe { leave_to_boot(&K) };
            }
            finish_guard();
            tick(&K);
            // SAFETY: cooperative single-CPU scenario.
            unsafe { yield_now(&K) }.unwrap();
        }
    }
    /// Boots the first thread from the bootstrap context; returns when the idle
    /// thread hands control back.
    fn start() {
        // SAFETY: K is a static, hooks are installed, nothing else runs.
        unsafe { reschedule(&K) }.unwrap();
        assert!(!TIMED_OUT.load(Ordering::SeqCst), "scenario did not finish");
        assert!(
            !OFF_STACK.load(Ordering::SeqCst),
            "a thread ran off its own stack"
        );
    }
    fn assert_clean(created: u64) {
        K.with(|k| {
            assert_eq!(k.sched().live_threads(), 1, "only idle remains");
            assert_eq!(k.stacks().stacks_in_use(), 1);
            assert_eq!(k.stacks().created_total(), created);
            assert_eq!(k.stacks().destroyed_total(), created - 1);
            k.check_accounting().unwrap();
            k.sched().check_invariants().unwrap();
            assert!(!k.switch_pending());
        });
    }

    extern "sysv64" fn ping_pong(arg: u64) -> i32 {
        let name = if arg == 0 { 'A' } else { 'B' };
        check_on_own_stack();
        for i in 0..3 {
            log(format!("{name}{i}"));
            // SAFETY: cooperative single-CPU scenario.
            unsafe { yield_now(&K) }.unwrap();
        }
        check_on_own_stack();
        10 + arg as i32
    }

    #[test]
    fn real_cooperative_switching_yield_resume_exit_and_reclaim() {
        let _g = setup();
        idle_with(idle);
        spawn(ping_pong, 0, 4);
        spawn(ping_pong, 1, 4);
        assert!(
            logged().is_empty(),
            "nothing runs before the first dispatch"
        );
        start();
        assert_eq!(logged(), ["A0", "B0", "A1", "B1", "A2", "B2"]);
        let mut st = STATUSES.lock().unwrap().clone();
        st.sort();
        assert_eq!(
            st,
            vec![(2, 10), (3, 11)],
            "return value became exit status"
        );
        // While terminated-but-still-on-its-stack, destroy was refused.
        let sd = SELF_DESTROY.lock().unwrap().clone();
        assert_eq!(sd, vec![Err(Error::Thread(thread::Error::StillOnCpu)); 2]);
        assert_clean(3);
        assert!(K.with(|k| k.switch_count()) >= 7);
    }

    extern "sysv64" fn waiter(_: u64) -> i32 {
        log("W0");
        // SAFETY: cooperative single-CPU scenario.
        let out = unsafe { block_current(&K, BlockReason::Event(1)) }.unwrap();
        let me = K.with(|k| k.sched().current().unwrap());
        let why = K.with(|k| k.sched().thread(me).unwrap().wake_reason());
        log(format!("W1 {out:?} {why:?}"));
        0
    }
    extern "sysv64" fn waker(_: u64) -> i32 {
        log("S0");
        let w = HANDLES.lock().unwrap()[0];
        let o = wake(&K, w).unwrap();
        log(format!("S1 {o:?}"));
        // SAFETY: cooperative single-CPU scenario.
        unsafe { yield_now(&K) }.unwrap();
        log("S2");
        0
    }

    #[test]
    fn real_block_and_wake() {
        let _g = setup();
        idle_with(idle);
        let w = spawn(waiter, 0, 4);
        HANDLES.lock().unwrap().push(w);
        spawn(waker, 0, 4);
        start();
        assert_eq!(
            logged(),
            ["W0", "S0", "S1 Woken", "W1 Blocked Event", "S2"],
            "a blocked thread is not run until woken, then resumes after its block call"
        );
        assert_clean(3);
    }

    extern "sysv64" fn sleeper(arg: u64) -> i32 {
        let start = K.with(|k| k.sched().now());
        // SAFETY: cooperative single-CPU scenario.
        unsafe { sleep_current(&K, arg) }.unwrap();
        let end = K.with(|k| k.sched().now());
        log(format!("S{arg} slept {}", end - start));
        0
    }

    #[test]
    fn real_sleep_wakes_at_the_deadline_in_deadline_order() {
        let _g = setup();
        idle_with(idle);
        spawn(sleeper, 5, 4);
        spawn(sleeper, 2, 4);
        start();
        assert_eq!(logged(), ["S2 slept 2", "S5 slept 5"]);
        assert_clean(3);
    }

    extern "sysv64" fn low(_: u64) -> i32 {
        log("L0");
        spawn(high, 0, 6); // publishing a higher-priority thread requests a reschedule
        let need = K.with(|k| k.sched().need_resched());
        // SAFETY: cooperative single-CPU scenario.
        let preempted = unsafe { preempt_point(&K) }.unwrap();
        log(format!("L1 need={need} preempted={preempted}"));
        0
    }
    extern "sysv64" fn high(_: u64) -> i32 {
        log("H");
        0
    }

    #[test]
    fn real_higher_priority_thread_preempts_at_the_preemption_point() {
        let _g = setup();
        idle_with(idle);
        spawn(low, 0, 2);
        start();
        assert_eq!(logged(), ["L0", "H", "L1 need=true preempted=true"]);
        assert_clean(3);
    }

    extern "sysv64" fn tag(arg: u64) -> i32 {
        log(format!("t{arg}"));
        0
    }

    #[test]
    fn real_dispatch_order_is_priority_then_fifo() {
        let _g = setup();
        idle_with(idle);
        for (id, prio) in [(1, 3), (2, 5), (3, 4), (4, 4), (5, 5)] {
            spawn(tag, id, prio);
        }
        start();
        assert_eq!(logged(), ["t2", "t5", "t3", "t4", "t1"]);
        assert_clean(6);
    }

    extern "sysv64" fn joiner(_: u64) -> i32 {
        log("J0");
        let target = HANDLES.lock().unwrap()[0];
        // SAFETY: cooperative single-CPU scenario.
        let out = unsafe { join_wait(&K, target) }.unwrap();
        let status = K.with(|k| k.sched().thread(target).unwrap().exit_status());
        log(format!("J1 {out:?} {status:?}"));
        0
    }
    extern "sysv64" fn target_thread(_: u64) -> i32 {
        log("T0");
        // SAFETY: cooperative single-CPU scenario.
        unsafe { yield_now(&K) }.unwrap();
        log("T1");
        3
    }

    #[test]
    fn real_join_waits_for_termination_and_sees_the_exit_status() {
        let _g = setup();
        idle_with(idle);
        // The target is created first so J can name it, but J runs first by priority.
        let t = spawn(target_thread, 0, 3);
        HANDLES.lock().unwrap().push(t);
        spawn(joiner, 0, 4);
        start();
        assert_eq!(logged(), ["J0", "T0", "T1", "J1 Blocked Some(3)"]);
        assert_clean(3);
    }

    extern "sysv64" fn blocker(arg: u64) -> i32 {
        // SAFETY: cooperative single-CPU scenario.
        unsafe { block_current(&K, BlockReason::Event(arg as u32)) }.unwrap();
        MISC.fetch_add(1, Ordering::SeqCst);
        0
    }
    extern "sysv64" fn idle_wake_all(_: u64) -> i32 {
        loop {
            let (live, blocked) = K.with(|k| {
                reap(k);
                let mut blocked = Vec::new();
                for i in 0..k.sched().capacity() {
                    if let Some(h) = k.sched().handle_at(i)
                        && k.sched().thread(h).unwrap().state() == State::Blocked
                    {
                        blocked.push(h);
                    }
                }
                (k.sched().live_threads(), blocked)
            });
            if live == 1 {
                // SAFETY: see finish_guard.
                unsafe { leave_to_boot(&K) };
            }
            if blocked.len() == 5 {
                MISC2.store(blocked.len() as u64, Ordering::SeqCst);
                for h in blocked {
                    wake(&K, h).unwrap();
                }
            }
            finish_guard();
            tick(&K);
            // SAFETY: cooperative single-CPU scenario.
            unsafe { yield_now(&K) }.unwrap();
        }
    }

    #[test]
    fn real_many_blocked_threads_all_resume_when_woken() {
        let _g = setup();
        idle_with(idle_wake_all);
        for i in 0..5 {
            spawn(blocker, i, 4);
        }
        start();
        assert_eq!(
            MISC2.load(Ordering::SeqCst),
            5,
            "all five were blocked at once"
        );
        assert_eq!(
            MISC.load(Ordering::SeqCst),
            5,
            "all five resumed after their block call"
        );
        assert_clean(6);
    }

    extern "sysv64" fn churn(arg: u64) -> i32 {
        for _ in 0..(arg % 3) {
            // SAFETY: cooperative single-CPU scenario.
            unsafe { yield_now(&K) }.unwrap();
        }
        MISC.fetch_add(1, Ordering::SeqCst);
        arg as i32
    }
    const TOTAL: u64 = 400;
    extern "sysv64" fn idle_churn(_: u64) -> i32 {
        let mut next = 0u64;
        loop {
            let live = K.with(|k| {
                reap(k);
                while next < TOTAL && k.sched().live_threads() < 5 {
                    let h = k.create(ThreadParams {
                        entry: fp(churn),
                        arg: next,
                        priority: Priority::new(1 + (next % 7) as u8).unwrap(),
                    });
                    if h.is_err() {
                        break;
                    }
                    next += 1;
                }
                k.sched().live_threads()
            });
            if live == 1 && next == TOTAL {
                // SAFETY: see finish_guard.
                unsafe { leave_to_boot(&K) };
            }
            finish_guard();
            tick(&K);
            // SAFETY: cooperative single-CPU scenario.
            unsafe { yield_now(&K) }.unwrap();
        }
    }

    #[test]
    fn real_repeated_create_run_exit_reclaim_reuses_stacks_without_leaks() {
        let _g = setup();
        idle_with(idle_churn);
        start();
        assert_eq!(
            MISC.load(Ordering::SeqCst),
            TOTAL,
            "every thread ran to completion"
        );
        let st = STATUSES.lock().unwrap();
        assert_eq!(st.len() as u64, TOTAL);
        let sum: i64 = st.iter().map(|&(_, s)| s as i64).sum();
        assert_eq!(
            sum,
            (0..TOTAL as i64).sum::<i64>(),
            "each exit status delivered once"
        );
        let mut ids: Vec<_> = st.iter().map(|&(id, _)| id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len() as u64, TOTAL, "thread ids unique");
        drop(st);
        assert_clean(TOTAL + 1);
        // Far more threads than stacks: slots were reused after real reclamation.
        assert!(TOTAL > SLOTS * 10);
    }

    #[test]
    fn real_sleep_state_does_not_leak_a_wakeup_to_other_threads() {
        // A sleeper that is explicitly woken early reports Cancelled and the
        // woken-early thread resumes without waiting for the deadline.
        extern "sysv64" fn long_sleeper(_: u64) -> i32 {
            // SAFETY: cooperative single-CPU scenario.
            unsafe { sleep_current(&K, 1_000_000) }.unwrap();
            let me = K.with(|k| k.sched().current().unwrap());
            let why = K.with(|k| k.sched().thread(me).unwrap().wake_reason());
            log(format!("woke {why:?}"));
            0
        }
        extern "sysv64" fn canceller(_: u64) -> i32 {
            let s = HANDLES.lock().unwrap()[0];
            log(format!("{:?}", wake(&K, s).unwrap()));
            0
        }
        let _g = setup();
        idle_with(idle);
        let s = spawn(long_sleeper, 0, 5);
        HANDLES.lock().unwrap().push(s);
        spawn(canceller, 0, 4);
        start();
        assert_eq!(
            logged(),
            [
                "Woken",
                format!("woke {:?}", WakeReason::Cancelled).as_str()
            ]
        );
        assert!(
            K.with(|k| k.sched().now()) < 100,
            "did not wait out the deadline"
        );
        assert_clean(3);
    }
}

#[cfg(test)]
mod cluster_tests {
    //! Multi-CPU bookkeeping: placement, remote wake, migration, FPU plumbing. No assembly runs;
    //! the CPUs are modelled by separate `Kernel`s in one `Cluster`.
    use super::*;
    use crate::kstack::GUARD_BYTES;
    use crate::kthread::MemError;
    use crate::thread::Priority;
    use std::cell::{Cell, RefCell};
    use std::prelude::v1::*;
    use std::thread_local;
    use std::vec;

    const BASE: u64 = 0x20_0000;
    const STACK: u64 = 16 * 1024;
    const SLOT: u64 = STACK + GUARD_BYTES;
    const ENTRY: u64 = 0x10_2000;

    struct Mem(Vec<u8>);
    impl StackMemory for Mem {
        fn write(&mut self, addr: u64, d: &[u8]) -> Result<(), MemError> {
            let s = addr.checked_sub(BASE).ok_or(MemError)? as usize;
            let e = s.checked_add(d.len()).ok_or(MemError)?;
            self.0.get_mut(s..e).ok_or(MemError)?.copy_from_slice(d);
            Ok(())
        }
        fn zero(&mut self, addr: u64, len: u64) -> Result<(), MemError> {
            let s = addr.checked_sub(BASE).ok_or(MemError)? as usize;
            let e = s.checked_add(len as usize).ok_or(MemError)?;
            self.0.get_mut(s..e).ok_or(MemError)?.fill(0);
            Ok(())
        }
    }

    fn kernel() -> Kernel<8, Mem> {
        let pool = StackPool::new(BASE, 8 * SLOT, STACK, 1 << 30).unwrap();
        let cfg = Config {
            text_start: 0x10_0000,
            text_end: 0x11_0000,
            trampoline: 0x10_0100,
        };
        Kernel::new(cfg, pool, Mem(vec![0xAA; (8 * SLOT) as usize])).unwrap()
    }
    fn params(prio: u8) -> ThreadParams {
        ThreadParams {
            entry: ENTRY,
            arg: 7,
            priority: Priority::new(prio).unwrap(),
        }
    }
    fn cluster() -> Cluster<8, Mem, 3> {
        let c = Cluster::new();
        for cpu in 0..3 {
            c.install(cpu, kernel()).unwrap();
            c.slot(cpu)
                .unwrap()
                .with(|k| k.create_idle(ENTRY, 0).unwrap());
        }
        c
    }

    #[test]
    fn placement_follows_least_loaded_and_skips_offline() {
        let c = cluster();
        assert_eq!(c.least_loaded(0b111), Some(0));
        c.create_on(0, params(3)).unwrap();
        c.create_on(0, params(3)).unwrap();
        c.create_on(1, params(3)).unwrap();
        assert_eq!(c.load(0), Some(2));
        assert_eq!(c.least_loaded(0b111), Some(2));
        assert_eq!(c.least_loaded(0b011), Some(1));
        assert_eq!(c.least_loaded(0), None);
        assert_eq!(c.create_on(9, params(3)), Err(ClusterError::BadCpu));
    }

    #[test]
    fn migration_moves_exactly_one_unstarted_thread_and_conserves_load() {
        let c = cluster();
        for _ in 0..4 {
            c.create_on(0, params(3)).unwrap();
        }
        let total = |c: &Cluster<8, Mem, 3>| (0..3).map(|i| c.load(i).unwrap()).sum::<usize>();
        assert_eq!(total(&c), 4);
        let g = c.migrate_unstarted(0, 1).unwrap().expect("movable");
        assert_eq!(g.cpu, 1);
        assert_eq!((c.load(0), c.load(1)), (Some(3), Some(1)));
        assert_eq!(total(&c), 4, "no thread lost or duplicated");
        assert_eq!(c.migrate_unstarted(0, 0), Err(ClusterError::BadCpu));
    }

    #[test]
    fn targeted_migration_moves_only_the_requested_process_thread() {
        let c = cluster();
        let unrelated = c.create_in_space_on(0, params(3), 0x31).unwrap();
        let requested = c.create_in_space_on(0, params(3), 0x42).unwrap();

        let moved = c
            .migrate_unstarted_handle(0, 1, Some(requested.handle))
            .unwrap()
            .expect("requested thread is movable");
        assert_eq!(moved.cpu, 1);
        assert_eq!(c.address_space_of(unrelated), Ok(0x31));
        assert_eq!(c.address_space_of(moved), Ok(0x42));
        assert_eq!(c.load(0), Some(1));
        assert_eq!(c.load(1), Some(1));

        // A started handle is not silently replaced by some other unstarted thread.
        c.slot(0).unwrap().with(|kernel| {
            let _ = kernel.sched_mut().schedule();
        });
        let remaining = c.create_in_space_on(0, params(3), 0x53).unwrap();
        assert_eq!(
            c.migrate_unstarted_handle(0, 1, Some(unrelated.handle)),
            Ok(None)
        );
        assert_eq!(c.address_space_of(remaining), Ok(0x53));
    }

    #[test]
    fn migration_preserves_process_address_space_identity() {
        let c = cluster();
        let original = c
            .create_in_space_on(0, params(3), 0x42)
            .expect("create process thread");
        assert_eq!(c.address_space_of(original), Ok(0x42));

        let moved = c.migrate_unstarted(0, 1).unwrap().expect("movable");
        assert_eq!(moved.cpu, 1);
        assert_eq!(c.address_space_of(moved), Ok(0x42));
        assert_eq!(c.load(0), Some(0));
        assert_eq!(c.load(1), Some(1));
    }

    #[test]
    fn migration_into_a_full_destination_keeps_the_thread_on_the_source() {
        let c = cluster();
        for _ in 0..7 {
            c.create_on(1, params(3)).unwrap(); // idle + 7 = all 8 slots
        }
        let original = c.create_in_space_on(0, params(3), 0x77).unwrap();
        assert!(c.migrate_unstarted(0, 1).is_err());
        assert_eq!(c.load(0), Some(1), "source thread remains runnable");
        assert_eq!(c.load(1), Some(7));
        assert_eq!(
            c.address_space_of(original),
            Ok(0x77),
            "failed destination allocation must not invalidate the source handle"
        );
    }

    #[test]
    fn started_threads_are_not_migrated() {
        let c = cluster();
        let g = c.create_on(0, params(3)).unwrap();
        c.slot(0).unwrap().with(|k| {
            let _ = k.sched_mut().schedule(); // idle->thread: it has now been selected
            let _ = g;
        });
        // After being selected it is Running: nothing Ready and unstarted remains.
        assert_eq!(c.migrate_unstarted(0, 1), Ok(None));
    }

    #[test]
    fn rebalance_moves_only_when_imbalance_is_two_or_more() {
        let c = cluster();
        c.create_on(0, params(3)).unwrap();
        assert_eq!(c.rebalance(0b111), Ok(false)); // 1 vs 0
        c.create_on(0, params(3)).unwrap();
        assert_eq!(c.rebalance(0b111), Ok(true)); // 2 vs 0
        assert_eq!(
            (c.load(0), c.load(1), c.load(2)),
            (Some(1), Some(1), Some(0))
        );
        assert_eq!(c.rebalance(0b111), Ok(false));
    }

    #[test]
    fn with_two_is_order_independent_and_rejects_same_slot() {
        let c = cluster();
        let (a, b) = (c.slot(0).unwrap(), c.slot(1).unwrap());
        KernelSlot::with_two(a, b, |x, y| assert_eq!((x.cpu(), y.cpu()), (0, 1)));
        KernelSlot::with_two(b, a, |x, y| assert_eq!((x.cpu(), y.cpu()), (1, 0)));
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            KernelSlot::with_two(a, a, |_, _| ())
        }));
        assert!(r.is_err());
    }

    #[test]
    fn concurrent_opposite_order_migrations_do_not_deadlock_or_lose_threads() {
        let c = std::sync::Arc::new(cluster());
        for _ in 0..3 {
            c.create_on(0, params(3)).unwrap();
            c.create_on(1, params(3)).unwrap();
        }
        let mut hs = vec![];
        for (from, to) in [(0, 1), (1, 0)] {
            let c = c.clone();
            hs.push(std::thread::spawn(move || {
                for _ in 0..500 {
                    let _ = c.migrate_unstarted(from, to);
                }
            }));
        }
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(c.load(0).unwrap() + c.load(1).unwrap(), 6);
    }

    // Benign thread-local hooks: CPU identity is per test thread; FPU init stamps a marker.
    thread_local! {
        static CPU: Cell<usize> = const { Cell::new(0) };
        static KICKS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    }
    fn h_cpu() -> usize {
        CPU.with(|c| c.get())
    }
    fn h_save() -> bool {
        false
    }
    fn h_restore(_: bool) {}
    fn h_nop() {}
    unsafe fn h_init(p: *mut u8) {
        unsafe { *p = 0x5A }
    }
    unsafe fn h_switch(_: *mut u8, _: *const u8) {}
    fn h_take() -> bool {
        false
    }
    fn h_kick(c: usize) {
        KICKS.with(|k| k.borrow_mut().push(c))
    }
    fn h_switch_thread(_: crate::thread::Handle, _: u64, _: AddressSpaceId) {}
    fn h_switch_complete(_: Option<crate::thread::Handle>) {}
    static TEST_HOOKS: CpuHooks = CpuHooks {
        cpu_id: h_cpu,
        irq_save: h_save,
        irq_restore: h_restore,
        preempt_disable: h_nop,
        preempt_enable: h_nop,
        fpu_init: h_init,
        fpu_switch: h_switch,
        set_resched: h_nop,
        take_resched: h_take,
        kick_cpu: h_kick,
        switch_thread: h_switch_thread,
        switch_complete: h_switch_complete,
    };

    #[test]
    fn remote_wake_kicks_the_owner_but_local_wake_does_not() {
        let _ = install_hooks(&TEST_HOOKS);
        let c = cluster();
        let g = c.create_on(1, params(3)).unwrap();
        // Make it Blocked so a wake is a real wake.
        c.slot(1).unwrap().with(|k| {
            let _ = k.sched_mut().schedule();
            let _ = k
                .sched_mut()
                .block_current(crate::thread::BlockReason::Sleep);
        });
        KICKS.with(|k| k.borrow_mut().clear());
        CPU.with(|x| x.set(0));
        let out = c.wake(g).unwrap();
        if out == WakeOutcome::Woken {
            assert_eq!(KICKS.with(|k| k.borrow().clone()), vec![1]);
        }
        KICKS.with(|k| k.borrow_mut().clear());
        CPU.with(|x| x.set(1));
        let _ = c.wake(g);
        assert!(KICKS.with(|k| k.borrow().is_empty()), "no self-kick");
        CPU.with(|x| x.set(0));
        assert_eq!(
            c.wake(GHandle {
                cpu: 7,
                handle: g.handle
            }),
            Err(ClusterError::BadCpu)
        );
    }

    #[test]
    fn process_wake_rejects_address_space_mismatch_before_touching_runqueue() {
        let c = cluster();
        let thread = c.create_in_space_on(1, params(3), 77).unwrap();
        assert_eq!(
            c.wake_in_space(thread, 78),
            Err(ClusterError::AddressSpaceMismatch)
        );
        // The mismatch check did not wake or mutate the still-Ready thread.
        assert_eq!(c.wake_in_space(thread, 77), Ok(WakeOutcome::AlreadyReady));
    }

    #[test]
    fn new_threads_get_a_clean_fpu_image_when_hooks_are_installed() {
        let _ = install_hooks(&TEST_HOOKS);
        let c = cluster();
        let g = c.create_on(0, params(3)).unwrap();
        let first = c.slot(0).unwrap().with(|k| k.fpu[g.handle.index()].0[0]);
        assert_eq!(first, 0x5A);
    }
}
