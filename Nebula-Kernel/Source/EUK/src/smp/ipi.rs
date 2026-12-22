//! Inter-processor interrupts: routing, dispatch and handlers (Mission C5).
//! SPDX-License-Identifier: Apache-2.0
//!
//! Vectors (C3 policy, `irq.rs`): 0xF0 reschedule, 0xF1 call-function, 0xF2 TLB shootdown,
//! 0xF3 stop, 0xF4 CPU-online; 0xF8 local-APIC timer; 0xFE APIC error; 0xFF spurious. The IDT
//! already has a gate for every vector (C2), all pointing at the common stub that calls
//! `euk_trap_dispatch`; under `euk_smp` that function hands vectors >= 0xF0 to [`dispatch`],
//! so "installing" a handler means adding it to [`route`].
//!
//! Handlers run with interrupts disabled (interrupt gates) in interrupt context
//! (`preempt::irq_enter`), must not block, and end with EOI. The spurious vector gets no EOI.
//!
//! Call-function mailbox: one slot per *target* CPU, driven by an atomic state machine
//! (IDLE -> FILLING -> POSTED -> RUNNING -> DONE -> IDLE). A timed-out sender can mark a
//! running call ABANDONED; the target returns that slot to IDLE when the call completes. The
//! callee is a plain `fn(usize)` and the argument a plain integer, so a late call never touches
//! the sender's stack.
use super::cpu_local::{self, CpuLocal, CpuState};
use super::local_apic::{self, Delivery, Target};
use super::{CpuId, MAX_CPUS, SmpError, preempt};
use crate::irq::{
    IPI_CALL_FUNCTION, IPI_CPU_ONLINE, IPI_RESCHEDULE, IPI_STOP, IPI_TLB_SHOOTDOWN,
    LAPIC_ERROR_VECTOR, LAPIC_TIMER_VECTOR, SPURIOUS_VECTOR,
};
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpiKind {
    Reschedule,
    CallFunction,
    TlbShootdown,
    Stop,
    CpuOnline,
}

impl IpiKind {
    pub const ALL: [IpiKind; 5] = [
        Self::Reschedule,
        Self::CallFunction,
        Self::TlbShootdown,
        Self::Stop,
        Self::CpuOnline,
    ];
    pub const fn vector(self) -> u8 {
        match self {
            Self::Reschedule => IPI_RESCHEDULE,
            Self::CallFunction => IPI_CALL_FUNCTION,
            Self::TlbShootdown => IPI_TLB_SHOOTDOWN,
            Self::Stop => IPI_STOP,
            Self::CpuOnline => IPI_CPU_ONLINE,
        }
    }
    pub const fn from_vector(v: u8) -> Option<Self> {
        match v {
            IPI_RESCHEDULE => Some(Self::Reschedule),
            IPI_CALL_FUNCTION => Some(Self::CallFunction),
            IPI_TLB_SHOOTDOWN => Some(Self::TlbShootdown),
            IPI_STOP => Some(Self::Stop),
            IPI_CPU_ONLINE => Some(Self::CpuOnline),
            _ => None,
        }
    }
    /// Index into the per-CPU `ipi_*` counters (`vector - 0xF0`).
    pub const fn counter_index(self) -> usize {
        (self.vector() - 0xF0) as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Ipi(IpiKind),
    Timer,
    ApicError,
    Spurious,
    /// Not an SMP vector: left to the C3 IRQ layer / fatal path.
    NotMine,
}

pub const fn route(vector: u8) -> Route {
    if let Some(k) = IpiKind::from_vector(vector) {
        return Route::Ipi(k);
    }
    match vector {
        LAPIC_TIMER_VECTOR => Route::Timer,
        LAPIC_ERROR_VECTOR => Route::ApicError,
        SPURIOUS_VECTOR => Route::Spurious,
        _ => Route::NotMine,
    }
}

// Policy checks at compile time: every SMP vector lives in the C3 reserved block and none collide.
const _: () = {
    let mut i = 0;
    while i < IpiKind::ALL.len() {
        let v = IpiKind::ALL[i].vector();
        assert!(crate::irq::is_ipi_vector(v));
        let mut j = i + 1;
        while j < IpiKind::ALL.len() {
            assert!(IpiKind::ALL[j].vector() != v);
            j += 1;
        }
        i += 1;
    }
    assert!(crate::irq::is_reserved_vector(LAPIC_TIMER_VECTOR));
    assert!(!crate::irq::is_ipi_vector(LAPIC_TIMER_VECTOR));
    assert!(crate::irq::is_reserved_vector(LAPIC_ERROR_VECTOR));
};

/// How IPIs leave this CPU.
pub trait IpiSender {
    fn send_fixed(&mut self, apic_id: u32, vector: u8) -> Result<(), SmpError>;
}

pub struct HwSender;
impl IpiSender for HwSender {
    fn send_fixed(&mut self, apic_id: u32, vector: u8) -> Result<(), SmpError> {
        local_apic::hw()?.send_ipi(Delivery::Fixed(vector), Target::Apic(apic_id))
    }
}

/// Sends `kind` to CPU `to`. The target must be `Online` (an offline CPU's APIC may not even be
/// enabled yet). A reschedule request to the calling CPU just sets the flag.
pub fn send<S: IpiSender>(s: &mut S, kind: IpiKind, to: CpuId) -> Result<(), SmpError> {
    let me = cpu_local::current();
    if to == me.id() {
        return match kind {
            IpiKind::Reschedule => {
                preempt::set_need_resched();
                Ok(())
            }
            _ => Err(SmpError::BadCpu),
        };
    }
    let target = cpu_local::cpu(to).ok_or(SmpError::BadCpu)?;
    let state = target.state();
    let allowed = match kind {
        IpiKind::Stop => matches!(
            state,
            CpuState::Starting | CpuState::Draining | CpuState::StopRequested
        ),
        _ => state == CpuState::Online,
    };
    if !allowed {
        return Err(SmpError::NotOnline);
    }
    s.send_fixed(target.apic(), kind.vector())?;
    me.ipi_sent[kind.counter_index()].fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// Sends to every online CPU except the caller. Returns how many were reached; the first
/// hard error is returned after attempting all targets.
pub fn send_all_others<S: IpiSender>(s: &mut S, kind: IpiKind) -> Result<u32, SmpError> {
    let me = cpu_local::current_id();
    let mut n = 0;
    let mut err = None;
    for id in 0..MAX_CPUS as u32 {
        if id == me || !cpu_local::cpu(id).is_some_and(|c| c.is_online()) {
            continue;
        }
        match send(s, kind, id) {
            Ok(()) => n += 1,
            Err(e) => err = err.or(Some(e)),
        }
    }
    err.map_or(Ok(n), Err)
}

// --- call-function mailbox ---------------------------------------------------------------

const MB_IDLE: u32 = 0;
const MB_POSTED: u32 = 1;
const MB_DONE: u32 = 2;
const MB_FILLING: u32 = 3;
const MB_RUNNING: u32 = 4;
const MB_ABANDONED: u32 = 5;

struct Mailbox {
    state: AtomicU32,
    func: AtomicUsize,
    arg: AtomicUsize,
}

impl Mailbox {
    const fn new() -> Self {
        Self {
            state: AtomicU32::new(MB_IDLE),
            func: AtomicUsize::new(0),
            arg: AtomicUsize::new(0),
        }
    }
}

#[cfg(not(test))]
static MAILBOXES: [Mailbox; MAX_CPUS] = [const { Mailbox::new() }; MAX_CPUS];

// Tests get a mailbox table per simulated machine, found through the slot table address.
#[cfg(test)]
fn mailboxes() -> &'static [Mailbox; MAX_CPUS] {
    static REG: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());
    let key = cpu_local::sim_world() as *const _ as usize;
    let mut r = REG.lock().unwrap();
    if let Some(&(_, p)) = r.iter().find(|(k, _)| *k == key) {
        // SAFETY: the pointer came from Box::leak below.
        return unsafe { &*(p as *const [Mailbox; MAX_CPUS]) };
    }
    let b: &'static [Mailbox; MAX_CPUS] = Box::leak(Box::new([const { Mailbox::new() }; MAX_CPUS]));
    r.push((key, b as *const _ as usize));
    b
}
#[cfg(not(test))]
fn mailboxes() -> &'static [Mailbox; MAX_CPUS] {
    &MAILBOXES
}

pub const CALL_SPIN_LIMIT: u64 = 200_000_000;

/// Posts `f(arg)` to `target` without waiting for it. Pair with [`wait_call`]. At most one call
/// may be outstanding per target mailbox; a second poster waits (bounded) for the slot. If an IPI
/// send reports an error after delivery has begun, the callback may still execute.
pub fn post_call<S: IpiSender>(
    s: &mut S,
    target: CpuId,
    f: fn(usize),
    arg: usize,
    spin_limit: u64,
) -> Result<(), SmpError> {
    if target == cpu_local::current_id() {
        return Err(SmpError::BadCpu);
    }
    let mb = mailboxes().get(target as usize).ok_or(SmpError::BadCpu)?;
    // Claim the slot (another CPU may be calling into the same target).
    let mut spins = 0u64;
    while mb
        .state
        .compare_exchange(MB_IDLE, MB_FILLING, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        spins += 1;
        if spins > spin_limit {
            return Err(SmpError::Busy);
        }
        core::hint::spin_loop();
    }
    mb.func.store(f as usize, Ordering::Relaxed);
    mb.arg.store(arg, Ordering::Relaxed);
    mb.state.store(MB_POSTED, Ordering::Release);
    if let Err(e) = send(s, IpiKind::CallFunction, target) {
        // The IPI send may race with delivery: cancel a queued call, or arrange for a running
        // call to release its slot when it finishes.
        withdraw_or_abandon(mb);
        return Err(e);
    }
    Ok(())
}

/// Withdraws a posted call, or marks a running call so its target reclaims the slot on return.
fn withdraw_or_abandon(mb: &Mailbox) {
    loop {
        match mb.state.load(Ordering::Acquire) {
            MB_POSTED => {
                if mb
                    .state
                    .compare_exchange(MB_POSTED, MB_IDLE, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    return;
                }
            }
            MB_RUNNING => {
                if mb
                    .state
                    .compare_exchange(
                        MB_RUNNING,
                        MB_ABANDONED,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    )
                    .is_ok()
                {
                    return;
                }
            }
            MB_DONE => {
                if mb
                    .state
                    .compare_exchange(MB_DONE, MB_IDLE, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    return;
                }
            }
            MB_IDLE | MB_FILLING | MB_ABANDONED => return,
            _ => return,
        }
    }
}

/// Waits for a call posted with [`post_call`] to finish. Must be called by the poster.
/// A timeout cancels a queued callback, but cannot stop one already running; that callback may
/// still complete after this function returns `Timeout`. Callers must treat its side effects as
/// indeterminate and avoid blindly retrying non-idempotent work.
pub fn wait_call(target: CpuId, spin_limit: u64) -> Result<(), SmpError> {
    let mb = mailboxes().get(target as usize).ok_or(SmpError::BadCpu)?;
    for _ in 0..spin_limit {
        if mb.state.load(Ordering::Acquire) == MB_DONE {
            if mb
                .state
                .compare_exchange(MB_DONE, MB_IDLE, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return Ok(());
            }
        }
        core::hint::spin_loop();
    }
    // Cancel a queued call. If it is already running, leave a marker for the target to reclaim.
    loop {
        match mb.state.load(Ordering::Acquire) {
            MB_POSTED => {
                if mb
                    .state
                    .compare_exchange(MB_POSTED, MB_IDLE, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    return Err(SmpError::Timeout);
                }
            }
            MB_RUNNING => {
                if mb
                    .state
                    .compare_exchange(
                        MB_RUNNING,
                        MB_ABANDONED,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    )
                    .is_ok()
                {
                    return Err(SmpError::Timeout);
                }
            }
            MB_DONE => {
                if mb
                    .state
                    .compare_exchange(MB_DONE, MB_IDLE, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    return Ok(());
                }
            }
            MB_IDLE | MB_ABANDONED => return Err(SmpError::Timeout),
            MB_FILLING => return Err(SmpError::Busy),
            _ => return Err(SmpError::Timeout),
        }
    }
}

/// Runs `f(arg)` on `target` (in its interrupt context) and waits for it to finish.
pub fn call_on<S: IpiSender>(
    s: &mut S,
    target: CpuId,
    f: fn(usize),
    arg: usize,
    spin_limit: u64,
) -> Result<(), SmpError> {
    post_call(s, target, f, arg, spin_limit)?;
    wait_call(target, spin_limit)
}

fn run_mailbox(cpu: &CpuLocal) {
    let Some(mb) = mailboxes().get(cpu.id() as usize) else {
        return;
    };
    if mb
        .state
        .compare_exchange(MB_POSTED, MB_RUNNING, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return; // nothing posted (stale or cancelled)
    }
    let f = mb.func.load(Ordering::Relaxed);
    let arg = mb.arg.load(Ordering::Relaxed);
    if f != 0 {
        // SAFETY: only `call_on` stores here, always a valid `fn(usize)`.
        let f: fn(usize) = unsafe { core::mem::transmute(f) };
        f(arg);
    }
    if mb
        .state
        .compare_exchange(MB_RUNNING, MB_DONE, Ordering::Release, Ordering::Relaxed)
        .is_err()
    {
        // The sender timed out while this callback was running. No sender remains to reclaim it.
        let _ =
            mb.state
                .compare_exchange(MB_ABANDONED, MB_IDLE, Ordering::Release, Ordering::Relaxed);
    }
}

// --- CPU-online announcements ------------------------------------------------------------------

static ANNOUNCED: AtomicU64 = AtomicU64::new(0);
static ONLINE_IPIS_SEEN: AtomicU32 = AtomicU32::new(0);

/// AP side: records this CPU in the announcement mask and tells the BSP with an IPI.
pub fn announce_online<S: IpiSender>(s: &mut S) -> Result<(), SmpError> {
    let me = cpu_local::current_id();
    ANNOUNCED.fetch_or(1u64 << me, Ordering::AcqRel);
    send(s, IpiKind::CpuOnline, 0)
}
pub fn announced_mask() -> u64 {
    ANNOUNCED.load(Ordering::Acquire)
}
pub fn online_ipis_seen() -> u32 {
    ONLINE_IPIS_SEEN.load(Ordering::Acquire)
}

// --- handlers --------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Resume,
    /// The CPU must halt forever (stop IPI).
    Halt,
}

/// Executes the handler for an IPI kind on the calling CPU. No EOI, no accounting of interrupt
/// context: [`dispatch`] does those.
pub fn handle(kind: IpiKind) -> Action {
    let cpu = cpu_local::current();
    let action = match kind {
        IpiKind::Reschedule => {
            preempt::set_need_resched();
            Action::Resume
        }
        IpiKind::CallFunction => {
            run_mailbox(cpu);
            Action::Resume
        }
        IpiKind::TlbShootdown => {
            super::shootdown::handle_ipi();
            Action::Resume
        }
        IpiKind::Stop => Action::Halt,
        IpiKind::CpuOnline => {
            ONLINE_IPIS_SEEN.fetch_add(1, Ordering::AcqRel);
            Action::Resume
        }
    };
    // Publish completion only after the handler's effects are visible. In particular, an
    // observer acquiring ipi_handled[Reschedule] must also observe need_resched being set.
    cpu.ipi_handled[kind.counter_index()].fetch_add(1, Ordering::Release);
    action
}

/// Entry from `euk_trap_dispatch` for vectors that [`route`] claims. Returns false if the vector
/// is not an SMP vector (caller keeps its normal handling).
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn dispatch(vector: u8) -> bool {
    let r = route(vector);
    if r == Route::NotMine {
        return false;
    }
    if r == Route::Spurious {
        // Spurious vectors never set an in-service bit: no EOI.
        cpu_local::current().ipi_handled[7].fetch_add(1, Ordering::Relaxed);
        return true;
    }
    preempt::irq_enter();
    let mut halt = false;
    match r {
        Route::Ipi(k) => {
            halt = handle(k) == Action::Halt;
            if !halt {
                eoi();
            }
        }
        Route::Timer => super::timer::handle_tick(),
        Route::ApicError => {
            if let Ok(mut a) = local_apic::hw() {
                a.write(crate::apic::REG_ESR, 0);
                let _ = a.read(crate::apic::REG_ESR);
                a.eoi();
            }
        }
        _ => {}
    }
    preempt::irq_exit();
    if halt {
        // Publish Stopped only after interrupt accounting is complete. Observers may
        // use this acknowledgement to begin a later restart sequence.
        cpu_local::current()
            .state
            .store(CpuState::Stopped as u8, Ordering::Release);
        loop {
            // SAFETY: the CPU was told to stop; interrupts stay off.
            unsafe { core::arch::asm!("cli", "hlt", options(nomem, nostack)) };
        }
    }
    true
}

#[cfg(all(target_arch = "x86_64", not(test)))]
fn eoi() {
    if let Ok(mut a) = local_apic::hw() {
        a.eoi();
    }
}

#[cfg(test)]
pub(crate) mod sim {
    //! A simulated IPI fabric for tests: one thread per CPU, delivery = setting a pending bit.
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    pub struct Bus {
        pub pending: [AtomicU32; MAX_CPUS],
        pub sent: AtomicU32,
        pub stop: AtomicBool,
    }
    impl Bus {
        pub fn new() -> Arc<Self> {
            Arc::new(Self {
                pending: [const { AtomicU32::new(0) }; MAX_CPUS],
                sent: AtomicU32::new(0),
                stop: AtomicBool::new(false),
            })
        }
    }
    #[derive(Clone)]
    pub struct BusSender(pub Arc<Bus>);
    impl IpiSender for BusSender {
        fn send_fixed(&mut self, apic_id: u32, vector: u8) -> Result<(), SmpError> {
            // Tests use apic id == cpu id.
            self.0.pending[apic_id as usize].fetch_or(1 << (vector - 0xF0), Ordering::AcqRel);
            self.0.sent.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }
    /// Delivers pending vectors for the calling simulated CPU until `stop`.
    pub fn cpu_loop(bus: &Bus, cpu: u32) {
        while !bus.stop.load(Ordering::Acquire) {
            let bits = bus.pending[cpu as usize].swap(0, Ordering::AcqRel);
            for k in IpiKind::ALL {
                if bits & (1 << (k.vector() - 0xF0)) != 0 {
                    let was = preempt::irq_save();
                    preempt::irq_enter();
                    let a = handle(k);
                    preempt::irq_exit();
                    preempt::irq_restore(was);
                    if a == Action::Halt {
                        cpu_local::current()
                            .state
                            .store(CpuState::Stopped as u8, Ordering::Release);
                        return;
                    }
                }
            }
            std::thread::yield_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sim::*;
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn world_with_online(n: u32) -> &'static [CpuLocal; MAX_CPUS] {
        let w = cpu_local::sim_world();
        for i in 0..n {
            cpu_local::init_slot(i, i, 0x1000 * (i as u64 + 1)).unwrap();
            w[i as usize]
                .state
                .store(CpuState::Online as u8, Ordering::SeqCst);
        }
        w
    }

    #[test]
    fn vectors_follow_the_c3_policy() {
        assert_eq!(IpiKind::Reschedule.vector(), 0xF0);
        assert_eq!(IpiKind::CallFunction.vector(), 0xF1);
        assert_eq!(IpiKind::TlbShootdown.vector(), 0xF2);
        assert_eq!(IpiKind::Stop.vector(), 0xF3);
        assert_eq!(IpiKind::CpuOnline.vector(), 0xF4);
        for k in IpiKind::ALL {
            assert_eq!(IpiKind::from_vector(k.vector()), Some(k));
            assert_eq!(route(k.vector()), Route::Ipi(k));
            assert!(
                !crate::irq::is_registrable(k.vector()),
                "IRQ layer must refuse these"
            );
        }
        assert_eq!(route(0xF8), Route::Timer);
        assert_eq!(route(0xFE), Route::ApicError);
        assert_eq!(route(0xFF), Route::Spurious);
        for v in 0..=0xEFu8 {
            assert_eq!(route(v), Route::NotMine, "vector {v:#x}");
        }
        assert_eq!(route(0xF5), Route::NotMine);
    }

    #[test]
    fn send_requires_online_target_and_counts() {
        let bus = Bus::new();
        let mut s = BusSender(bus.clone());
        world_with_online(2);
        cpu_local::sim_set_cpu(0);
        assert_eq!(send(&mut s, IpiKind::Reschedule, 1), Ok(()));
        assert_eq!(bus.pending[1].load(Ordering::SeqCst), 1);
        assert_eq!(
            cpu_local::cpu(0).unwrap().ipi_sent[0].load(Ordering::SeqCst),
            1
        );
        assert_eq!(
            send(&mut s, IpiKind::Reschedule, 5),
            Err(SmpError::NotOnline)
        );
        assert_eq!(send(&mut s, IpiKind::Reschedule, 99), Err(SmpError::BadCpu));
        assert_eq!(
            send(&mut s, IpiKind::Stop, 0),
            Err(SmpError::BadCpu),
            "no IPI to self"
        );
        assert_eq!(
            bus.sent.load(Ordering::SeqCst),
            1,
            "failed sends reach no hardware"
        );
    }

    #[test]
    fn reschedule_to_self_sets_flag_without_hardware() {
        let bus = Bus::new();
        let mut s = BusSender(bus.clone());
        world_with_online(1);
        cpu_local::sim_set_cpu(0);
        cpu_local::current()
            .need_resched
            .store(false, Ordering::SeqCst);
        send(&mut s, IpiKind::Reschedule, 0).unwrap();
        assert!(cpu_local::current().need_resched.load(Ordering::SeqCst));
        assert_eq!(bus.sent.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn handlers_update_the_receiving_cpu_only() {
        world_with_online(3);
        cpu_local::sim_set_cpu(2);
        assert_eq!(handle(IpiKind::Reschedule), Action::Resume);
        assert!(
            cpu_local::cpu(2)
                .unwrap()
                .need_resched
                .load(Ordering::SeqCst)
        );
        assert!(
            !cpu_local::cpu(1)
                .unwrap()
                .need_resched
                .load(Ordering::SeqCst)
        );
        assert_eq!(
            cpu_local::cpu(2).unwrap().ipi_handled[0].load(Ordering::SeqCst),
            1
        );
        assert_eq!(handle(IpiKind::Stop), Action::Halt);
        assert_eq!(
            cpu_local::cpu(2).unwrap().state(),
            CpuState::Online,
            "the hardware dispatcher publishes Stopped after IRQ accounting"
        );
    }

    #[test]
    fn ipis_between_threads_are_delivered_and_handled() {
        let w = world_with_online(4);
        let bus = Bus::new();
        let mut hs = vec![];
        for cpu in 1..4u32 {
            let bus = bus.clone();
            hs.push(std::thread::spawn(move || {
                cpu_local::sim_adopt(w, cpu);
                cpu_loop(&bus, cpu);
            }));
        }
        cpu_local::sim_set_cpu(0);
        let mut s = BusSender(bus.clone());
        for _ in 0..200 {
            assert_eq!(send_all_others(&mut s, IpiKind::Reschedule), Ok(3));
            std::thread::yield_now();
        }
        // Wait for delivery.
        for _ in 0..2000 {
            if (1..4).all(|c| w[c].ipi_handled[0].load(Ordering::SeqCst) >= 1) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        bus.stop.store(true, Ordering::SeqCst);
        for h in hs {
            h.join().unwrap();
        }
        for c in 1..4 {
            assert!(
                w[c].ipi_handled[0].load(Ordering::SeqCst) >= 1,
                "cpu {c} got no IPI"
            );
            assert!(w[c].need_resched.load(Ordering::SeqCst));
            assert_eq!(
                w[c].irq_depth.load(Ordering::SeqCst),
                0,
                "interrupt depth balanced"
            );
        }
        assert_eq!(w[0].ipi_sent[0].load(Ordering::SeqCst), 600);
    }

    static CALLED: AtomicU32 = AtomicU32::new(0);
    static CALLED_ON: AtomicU32 = AtomicU32::new(99);
    static CALL_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn target_fn(arg: usize) {
        CALLED.fetch_add(arg as u32, Ordering::SeqCst);
        CALLED_ON.store(cpu_local::current_id(), Ordering::SeqCst);
        assert!(
            preempt::in_interrupt(),
            "call-function runs in interrupt context"
        );
    }

    #[test]
    fn call_function_runs_on_the_target_and_waits() {
        let _guard = CALL_TEST_LOCK.lock().unwrap();
        let w = world_with_online(2);
        let bus = Bus::new();
        let b2 = bus.clone();
        let h = std::thread::spawn(move || {
            cpu_local::sim_adopt(w, 1);
            cpu_loop(&b2, 1);
        });
        cpu_local::sim_set_cpu(0);
        let mut s = BusSender(bus.clone());
        CALLED.store(0, Ordering::SeqCst);
        call_on(&mut s, 1, target_fn, 7, CALL_SPIN_LIMIT).unwrap();
        assert_eq!(CALLED.load(Ordering::SeqCst), 7);
        assert_eq!(CALLED_ON.load(Ordering::SeqCst), 1);
        // Mailbox is reusable.
        call_on(&mut s, 1, target_fn, 1, CALL_SPIN_LIMIT).unwrap();
        assert_eq!(CALLED.load(Ordering::SeqCst), 8);
        bus.stop.store(true, Ordering::SeqCst);
        h.join().unwrap();
        assert_eq!(
            call_on(&mut s, 0, target_fn, 1, 10),
            Err(SmpError::BadCpu),
            "not to self"
        );
    }

    #[test]
    fn call_function_to_unresponsive_cpu_times_out_and_cancels() {
        let _guard = CALL_TEST_LOCK.lock().unwrap();
        world_with_online(2);
        cpu_local::sim_set_cpu(0);
        let bus = Bus::new();
        let mut s = BusSender(bus.clone());
        CALLED.store(0, Ordering::SeqCst);
        assert_eq!(
            call_on(&mut s, 1, target_fn, 5, 10_000),
            Err(SmpError::Timeout)
        );
        // The cancelled call must never run, even if the target wakes up later.
        let w = cpu_local::sim_world();
        cpu_local::sim_set_cpu(1);
        run_mailbox(&w[1]);
        assert_eq!(CALLED.load(Ordering::SeqCst), 0);
        cpu_local::sim_set_cpu(0);
        // And the slot is free again.
        assert_eq!(
            call_on(&mut s, 1, target_fn, 5, 10_000),
            Err(SmpError::Timeout)
        );
    }

    static BLOCK_STARTED: AtomicU32 = AtomicU32::new(0);
    static BLOCK_RELEASE: AtomicU32 = AtomicU32::new(0);

    fn blocked_target_fn(arg: usize) {
        BLOCK_STARTED.store(1, Ordering::Release);
        while BLOCK_RELEASE.load(Ordering::Acquire) == 0 {
            core::hint::spin_loop();
        }
        CALLED.fetch_add(arg as u32, Ordering::SeqCst);
    }

    #[test]
    fn timed_out_running_call_releases_mailbox_after_target_finishes() {
        let _guard = CALL_TEST_LOCK.lock().unwrap();
        let w = world_with_online(2);
        let bus = Bus::new();
        let b2 = bus.clone();
        let h = std::thread::spawn(move || {
            cpu_local::sim_adopt(w, 1);
            cpu_loop(&b2, 1);
        });
        cpu_local::sim_set_cpu(0);
        let mut s = BusSender(bus.clone());
        CALLED.store(0, Ordering::SeqCst);
        BLOCK_STARTED.store(0, Ordering::SeqCst);
        BLOCK_RELEASE.store(0, Ordering::SeqCst);

        post_call(&mut s, 1, blocked_target_fn, 3, CALL_SPIN_LIMIT).unwrap();
        for _ in 0..1_000_000 {
            if BLOCK_STARTED.load(Ordering::Acquire) != 0 {
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(
            BLOCK_STARTED.load(Ordering::Acquire),
            1,
            "target entered callback"
        );
        assert_eq!(wait_call(1, 1), Err(SmpError::Timeout));

        BLOCK_RELEASE.store(1, Ordering::Release);
        for _ in 0..1_000_000 {
            if mailboxes()[1].state.load(Ordering::Acquire) == MB_IDLE {
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(mailboxes()[1].state.load(Ordering::Acquire), MB_IDLE);
        call_on(&mut s, 1, target_fn, 7, CALL_SPIN_LIMIT).unwrap();
        assert_eq!(CALLED.load(Ordering::SeqCst), 10);

        bus.stop.store(true, Ordering::SeqCst);
        h.join().unwrap();
    }

    #[test]
    fn call_function_to_offline_cpu_is_withdrawn() {
        world_with_online(1);
        cpu_local::sim_set_cpu(0);
        let mut s = BusSender(Bus::new());
        assert_eq!(
            call_on(&mut s, 3, target_fn, 1, 1000),
            Err(SmpError::NotOnline)
        );
        assert_eq!(
            call_on(&mut s, 3, target_fn, 1, 1000),
            Err(SmpError::NotOnline),
            "slot not leaked"
        );
    }

    #[test]
    fn concurrent_callers_into_one_target_serialise() {
        let w = world_with_online(4);
        let bus = Bus::new();
        let b2 = bus.clone();
        let target = std::thread::spawn(move || {
            cpu_local::sim_adopt(w, 3);
            cpu_loop(&b2, 3);
        });
        static SUM: AtomicU32 = AtomicU32::new(0);
        fn add(a: usize) {
            SUM.fetch_add(a as u32, Ordering::SeqCst);
        }
        SUM.store(0, Ordering::SeqCst);
        let done = std::sync::Arc::new(AtomicBool::new(false));
        let mut callers = vec![];
        for cpu in 0..3u32 {
            let bus = bus.clone();
            callers.push(std::thread::spawn(move || {
                cpu_local::sim_adopt(w, cpu);
                let mut s = BusSender(bus);
                for _ in 0..200 {
                    call_on(&mut s, 3, add, 1, CALL_SPIN_LIMIT).unwrap();
                }
            }));
        }
        for c in callers {
            c.join().unwrap();
        }
        done.store(true, Ordering::SeqCst);
        bus.stop.store(true, Ordering::SeqCst);
        target.join().unwrap();
        assert_eq!(SUM.load(Ordering::SeqCst), 600);
    }

    #[test]
    fn online_announcements() {
        let w = world_with_online(3);
        cpu_local::sim_set_cpu(2);
        let bus = Bus::new();
        let mut s = BusSender(bus.clone());
        let before = announced_mask();
        announce_online(&mut s).unwrap();
        assert_ne!(announced_mask() & (1 << 2), 0);
        let _ = before;
        assert_eq!(bus.pending[0].load(Ordering::SeqCst), 1 << 4);
        cpu_local::sim_set_cpu(0);
        let seen = online_ipis_seen();
        handle(IpiKind::CpuOnline);
        assert_eq!(online_ipis_seen(), seen + 1);
        let _ = w;
    }
}
