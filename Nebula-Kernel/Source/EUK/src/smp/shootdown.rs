//! Cross-CPU TLB shootdown (Mission C5). SPDX-License-Identifier: Apache-2.0
//!
//! One shootdown "round" at a time (system-wide). The initiator publishes the request, sets the
//! `pending` mask to the target CPUs, sends a TLB-shootdown IPI (vector 0xF2) to each, flushes its
//! own TLB, then waits for `pending` to drain. Each target flushes, then clears its own bit
//! (release) in its IPI handler: that clear is the acknowledgement.
//!
//! Deadlock freedom: an initiator waiting for the round (or for acks) usually has interrupts off
//! (it is inside a lock). It therefore *services* shootdown requests addressed to itself while it
//! spins, so two CPUs shooting down at once cannot wait on each other.
//!
//! Bounded failure: waiting is bounded. On timeout the still-pending CPUs are reported in
//! [`ShootError::Timeout`], recorded in `stale`, and the round is released. A stale CPU does a
//! full flush the next time it handles an IPI, but until then its TLB may hold old translations:
//! callers must not reuse the affected frames (the error says so; `TlbInvalidator` callers see
//! `TlbError::HardwareFault`, which the VM treats as "TLB uncertain").
//!
//! VM integration: [`ClusterTlb`] implements the VM's `TlbInvalidator` so existing VM code that is
//! generic over it becomes SMP-correct by being given a `ClusterTlb`.
use super::cpu_local;
use super::ipi::{IpiKind, IpiSender, send};
use super::MAX_CPUS;
#[cfg(test)]
use super::SmpError;
use crate::e3::vm::tlb::{TlbError, TlbInvalidator};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub const PAGE_SIZE: u64 = 4096;
/// Above this many pages a range request becomes a full flush.
pub const RANGE_FULL_FLUSH_PAGES: u64 = 32;
pub const SHOOTDOWN_SPIN_LIMIT: u64 = 400_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Page(u64),
    Range { start: u64, pages: u64 },
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShootError {
    Invalid,
    /// Could not get the round in time.
    Busy,
    /// These CPUs (bit mask) did not acknowledge in time; their TLBs are stale.
    Timeout { missing: u64 },
    /// IPIs to these CPUs could not be sent.
    Ipi { unreachable: u64 },
}

const fn canonical(a: u64) -> bool {
    (a >> 47) == 0 || (a >> 47) == 0x1FFFF
}

impl Request {
    /// Checks addresses and normalises large ranges to `All`.
    pub fn normalise(self) -> Result<Request, ShootError> {
        match self {
            Request::Page(a) if canonical(a) => Ok(Request::Page(a & !(PAGE_SIZE - 1))),
            Request::Range { start, pages } => {
                if pages == 0 || start % PAGE_SIZE != 0 || !canonical(start) {
                    return Err(ShootError::Invalid);
                }
                let bytes = pages.checked_mul(PAGE_SIZE).ok_or(ShootError::Invalid)?;
                let last = start.checked_add(bytes - 1).ok_or(ShootError::Invalid)?;
                if !canonical(last) {
                    return Err(ShootError::Invalid);
                }
                Ok(if pages > RANGE_FULL_FLUSH_PAGES { Request::All } else { Request::Range { start, pages } })
            }
            Request::All => Ok(Request::All),
            Request::Page(_) => Err(ShootError::Invalid),
        }
    }
}

/// Flushes the calling CPU's TLB.
pub trait LocalFlush {
    fn invlpg(&mut self, addr: u64);
    fn flush_all(&mut self);
}

/// Applies a normalised request locally.
pub fn apply<L: LocalFlush>(local: &mut L, r: Request) {
    match r {
        Request::Page(a) => local.invlpg(a),
        Request::Range { start, pages } => {
            for i in 0..pages {
                local.invlpg(start + i * PAGE_SIZE);
            }
        }
        Request::All => local.flush_all(),
    }
}

const K_NONE: u32 = 0;
const K_PAGE: u32 = 1;
const K_RANGE: u32 = 2;
const K_ALL: u32 = 3;

pub struct Shootdown {
    round: AtomicU32,
    kind: AtomicU32,
    addr: AtomicU64,
    pages: AtomicU64,
    pending: AtomicU64,
    stale: AtomicU64,
    pub rounds: AtomicU64,
    pub remote_flushes: AtomicU64,
}

impl Default for Shootdown {
    fn default() -> Self {
        Self::new()
    }
}

impl Shootdown {
    pub const fn new() -> Self {
        Self {
            round: AtomicU32::new(0),
            kind: AtomicU32::new(K_NONE),
            addr: AtomicU64::new(0),
            pages: AtomicU64::new(0),
            pending: AtomicU64::new(0),
            stale: AtomicU64::new(0),
            rounds: AtomicU64::new(0),
            remote_flushes: AtomicU64::new(0),
        }
    }

    pub fn pending_mask(&self) -> u64 {
        self.pending.load(Ordering::Acquire)
    }
    /// CPUs whose TLB may be stale after a timed-out round.
    pub fn stale_mask(&self) -> u64 {
        self.stale.load(Ordering::Acquire)
    }

    fn store_req(&self, r: Request) {
        let (k, a, p) = match r {
            Request::Page(a) => (K_PAGE, a, 1),
            Request::Range { start, pages } => (K_RANGE, start, pages),
            Request::All => (K_ALL, 0, 0),
        };
        self.addr.store(a, Ordering::Relaxed);
        self.pages.store(p, Ordering::Relaxed);
        self.kind.store(k, Ordering::Release);
    }

    fn load_req(&self) -> Request {
        match self.kind.load(Ordering::Acquire) {
            K_PAGE => Request::Page(self.addr.load(Ordering::Relaxed)),
            K_RANGE => Request::Range {
                start: self.addr.load(Ordering::Relaxed),
                pages: self.pages.load(Ordering::Relaxed),
            },
            // K_ALL or anything unexpected: the safe answer is the full flush.
            _ => Request::All,
        }
    }

    /// Target side: acknowledges a request addressed to the calling CPU, if any. Safe to call
    /// from the IPI handler and from spin loops. Returns true if a flush was performed.
    pub fn service<L: LocalFlush>(&self, local: &mut L) -> bool {
        let me = 1u64 << cpu_local::current_id();
        let mut did = false;
        if self.stale.fetch_and(!me, Ordering::AcqRel) & me != 0 {
            // We missed a round earlier: flush everything before trusting any entry.
            local.flush_all();
            did = true;
        }
        if self.pending.load(Ordering::Acquire) & me != 0 {
            apply(local, self.load_req());
            self.remote_flushes.fetch_add(1, Ordering::Relaxed);
            self.pending.fetch_and(!me, Ordering::AcqRel); // the acknowledgement
            did = true;
        }
        did
    }

    /// IPI handler body: like `service`, but an IPI with nothing pending (a cancelled round)
    /// still flushes everything, conservatively.
    pub fn handle<L: LocalFlush>(&self, local: &mut L) {
        if !self.service(local) {
            local.flush_all();
        }
    }

    /// Invalidates `req` on the calling CPU and on every online CPU in `targets` (bit mask of
    /// logical ids; the caller's own bit is ignored).
    pub fn run<S: IpiSender, L: LocalFlush>(
        &self,
        sender: &mut S,
        local: &mut L,
        req: Request,
        targets: u64,
        spin_limit: u64,
    ) -> Result<(), ShootError> {
        let req = req.normalise()?;
        let me_id = cpu_local::current_id();
        let me = 1u64 << me_id;
        // 1. Get the round, servicing requests aimed at us while we wait.
        let mut spins = 0u64;
        while self.round.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_err() {
            self.service(local);
            spins += 1;
            if spins > spin_limit {
                return Err(ShootError::Busy);
            }
            core::hint::spin_loop();
        }
        self.rounds.fetch_add(1, Ordering::Relaxed);
        let result = self.run_round(sender, local, req, targets & !me, spin_limit);
        self.round.store(0, Ordering::Release);
        result
    }

    fn run_round<S: IpiSender, L: LocalFlush>(
        &self,
        sender: &mut S,
        local: &mut L,
        req: Request,
        targets: u64,
        spin_limit: u64,
    ) -> Result<(), ShootError> {
        // Only CPUs that can hold translations matter.
        let mut mask = 0u64;
        for id in 0..MAX_CPUS as u32 {
            if targets & (1 << id) != 0 && cpu_local::cpu(id).is_some_and(|c| c.is_online()) {
                mask |= 1 << id;
            }
        }
        self.store_req(req);
        self.pending.store(mask, Ordering::Release);
        let mut unreachable = 0u64;
        for id in 0..MAX_CPUS as u32 {
            if mask & (1 << id) != 0 && send(sender, IpiKind::TlbShootdown, id).is_err() {
                unreachable |= 1 << id;
                self.pending.fetch_and(!(1 << id), Ordering::AcqRel);
                self.stale.fetch_or(1 << id, Ordering::AcqRel);
            }
        }
        apply(local, req);
        let mut spins = 0u64;
        while self.pending.load(Ordering::Acquire) != 0 {
            self.service(local);
            spins += 1;
            if spins > spin_limit {
                let missing = self.pending.swap(0, Ordering::AcqRel);
                self.stale.fetch_or(missing, Ordering::AcqRel);
                return Err(ShootError::Timeout { missing });
            }
            core::hint::spin_loop();
        }
        if unreachable != 0 {
            return Err(ShootError::Ipi { unreachable });
        }
        Ok(())
    }
}

// --- global instance and hardware flush ------------------------------------------------------

pub static SHOOTDOWN: Shootdown = Shootdown::new();

#[cfg(all(target_arch = "x86_64", not(test)))]
pub struct HwFlush;

#[cfg(all(target_arch = "x86_64", not(test)))]
impl LocalFlush for HwFlush {
    fn invlpg(&mut self, addr: u64) {
        // SAFETY: ring 0; `addr` was checked canonical by `Request::normalise`.
        unsafe { core::arch::asm!("invlpg [{}]", in(reg) addr, options(nostack, preserves_flags)) };
    }
    fn flush_all(&mut self) {
        // SAFETY: rewriting CR3 with its own value flushes non-global translations.
        unsafe {
            core::arch::asm!("mov {t}, cr3", "mov cr3, {t}", t = out(reg) _, options(nostack, preserves_flags));
        }
    }
}

/// Called by the IPI dispatcher on the target CPU.
pub fn handle_ipi() {
    #[cfg(all(target_arch = "x86_64", not(test)))]
    SHOOTDOWN.handle(&mut HwFlush);
    #[cfg(any(test, not(target_arch = "x86_64")))]
    SHOOTDOWN.handle(&mut NullFlush);
}

#[cfg(any(test, not(target_arch = "x86_64")))]
struct NullFlush;
#[cfg(any(test, not(target_arch = "x86_64")))]
impl LocalFlush for NullFlush {
    fn invlpg(&mut self, _: u64) {}
    fn flush_all(&mut self) {}
}

/// Kernel entry point: invalidate `req` everywhere in `targets`, from the calling CPU.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn shootdown(req: Request, targets: u64) -> Result<(), ShootError> {
    SHOOTDOWN.run(&mut super::ipi::HwSender, &mut HwFlush, req, targets, SHOOTDOWN_SPIN_LIMIT)
}

// --- VM integration -----------------------------------------------------------------------

/// `TlbInvalidator` for the VM subsystem that also invalidates the CPUs in `targets`.
pub struct ClusterTlb<'a, S: IpiSender, L: LocalFlush> {
    pub sd: &'a Shootdown,
    pub sender: S,
    pub local: L,
    pub targets: u64,
    pub spin_limit: u64,
}

impl<S: IpiSender, L: LocalFlush> ClusterTlb<'_, S, L> {
    fn go(&mut self, r: Request) -> Result<(), TlbError> {
        self.sd
            .run(&mut self.sender, &mut self.local, r, self.targets, self.spin_limit)
            .map_err(|_| TlbError::HardwareFault)
    }
}

impl<S: IpiSender, L: LocalFlush> TlbInvalidator for ClusterTlb<'_, S, L> {
    fn invalidate_page(&mut self, v: u64) -> Result<(), TlbError> {
        self.go(Request::Page(v))
    }
    fn invalidate_all(&mut self) -> Result<(), TlbError> {
        self.go(Request::All)
    }
}

#[cfg(test)]
mod tests {
    use super::super::ipi::sim::{Bus, BusSender};
    use super::super::cpu_local::CpuState;
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Rec {
        pages: Vec<u64>,
        alls: u32,
    }
    impl LocalFlush for Rec {
        fn invlpg(&mut self, a: u64) {
            self.pages.push(a)
        }
        fn flush_all(&mut self) {
            self.alls += 1
        }
    }

    fn online(n: u32) -> &'static [cpu_local::CpuLocal; MAX_CPUS] {
        let w = cpu_local::sim_world();
        for i in 0..n {
            cpu_local::init_slot(i, i, 0x1000 * (i as u64 + 1)).unwrap();
            w[i as usize].state.store(CpuState::Online as u8, Ordering::SeqCst);
        }
        w
    }

    #[test]
    fn request_validation_and_normalisation() {
        assert_eq!(Request::Page(0x1234).normalise(), Ok(Request::Page(0x1000)));
        assert_eq!(Request::Page(0x0000_8000_0000_0000).normalise(), Err(ShootError::Invalid));
        assert_eq!(Request::Page(0xFFFF_8000_0000_0000).normalise(), Ok(Request::Page(0xFFFF_8000_0000_0000)));
        assert_eq!(Request::Range { start: 0x1000, pages: 0 }.normalise(), Err(ShootError::Invalid));
        assert_eq!(Request::Range { start: 0x1001, pages: 1 }.normalise(), Err(ShootError::Invalid));
        assert_eq!(Request::Range { start: 0x1000, pages: u64::MAX }.normalise(), Err(ShootError::Invalid));
        assert_eq!(
            Request::Range { start: 0x7FFF_FFFF_F000, pages: 2 }.normalise(),
            Err(ShootError::Invalid),
            "crosses the canonical hole"
        );
        assert_eq!(
            Request::Range { start: 0x1000, pages: 8 }.normalise(),
            Ok(Request::Range { start: 0x1000, pages: 8 })
        );
        assert_eq!(Request::Range { start: 0x1000, pages: 33 }.normalise(), Ok(Request::All));
    }

    #[test]
    fn apply_expands_ranges() {
        let mut r = Rec::default();
        apply(&mut r, Request::Range { start: 0x4000, pages: 3 });
        assert_eq!(r.pages, vec![0x4000, 0x5000, 0x6000]);
        apply(&mut r, Request::All);
        assert_eq!(r.alls, 1);
    }

    #[test]
    fn single_cpu_round_is_local_only() {
        online(1);
        cpu_local::sim_set_cpu(0);
        let sd = Shootdown::new();
        let bus = Bus::new();
        let mut rec = Rec::default();
        sd.run(&mut BusSender(bus.clone()), &mut rec, Request::Page(0x5000), 0b1, 1000).unwrap();
        assert_eq!(rec.pages, vec![0x5000], "caller always flushes itself");
        assert_eq!(bus.sent.load(Ordering::SeqCst), 0);
        assert_eq!(sd.pending_mask(), 0);
    }

    #[test]
    fn offline_targets_are_not_signalled() {
        online(1);
        cpu_local::sim_set_cpu(0);
        let sd = Shootdown::new();
        let bus = Bus::new();
        let mut rec = Rec::default();
        sd.run(&mut BusSender(bus.clone()), &mut rec, Request::All, 0b1110, 1000).unwrap();
        assert_eq!(bus.sent.load(Ordering::SeqCst), 0, "CPUs 1-3 are offline");
        assert_eq!(rec.alls, 1);
    }

    #[test]
    fn silent_target_times_out_with_a_stale_mask_and_releases_the_round() {
        online(3);
        cpu_local::sim_set_cpu(0);
        let sd = Shootdown::new();
        let bus = Bus::new();
        let mut rec = Rec::default();
        let r = sd.run(&mut BusSender(bus.clone()), &mut rec, Request::Page(0x9000), 0b110, 5000);
        assert_eq!(r, Err(ShootError::Timeout { missing: 0b110 }));
        assert_eq!(sd.stale_mask(), 0b110);
        assert_eq!(sd.pending_mask(), 0, "round is released, not wedged");
        assert_eq!(rec.pages, vec![0x9000], "the initiator still flushed itself");
        // The silent CPU eventually handles the IPI: it must do a full flush (it is stale) plus
        // the (now cancelled) request.
        cpu_local::sim_set_cpu(1);
        let mut late = Rec::default();
        sd.handle(&mut late);
        assert_eq!(late.alls, 1);
        assert_eq!(sd.stale_mask(), 0b100);
        // And the system can run another round afterwards.
        cpu_local::sim_set_cpu(0);
        let r = sd.run(&mut BusSender(bus), &mut Rec::default(), Request::All, 0, 100);
        assert_eq!(r, Ok(()));
    }

    #[test]
    fn unreachable_target_is_reported_not_waited_for() {
        struct Failing;
        impl IpiSender for Failing {
            fn send_fixed(&mut self, _: u32, _: u8) -> Result<(), SmpError> {
                Err(SmpError::Hardware)
            }
        }
        online(2);
        cpu_local::sim_set_cpu(0);
        let sd = Shootdown::new();
        let r = sd.run(&mut Failing, &mut Rec::default(), Request::All, 0b10, 1_000_000);
        assert_eq!(r, Err(ShootError::Ipi { unreachable: 0b10 }));
        assert_eq!(sd.stale_mask(), 0b10);
    }

    #[test]
    fn spurious_ipi_without_pending_flushes_everything() {
        online(2);
        cpu_local::sim_set_cpu(1);
        let sd = Shootdown::new();
        let mut r = Rec::default();
        sd.handle(&mut r);
        assert_eq!((r.alls, r.pages.len()), (1, 0));
    }

    /// Real concurrency: 4 simulated CPUs, each with a "TLB entry" for a shared page. CPU 0 and
    /// CPU 1 both repeatedly unmap + shoot down (they must service each other's requests while
    /// waiting), CPUs 2 and 3 keep using their translations. After every round no remote CPU may
    /// still hold the translation.
    #[test]
    fn concurrent_shootdowns_complete_and_leave_no_stale_entries() {
        let w = online(4);
        let sd: &'static Shootdown = Box::leak(Box::new(Shootdown::new()));
        let bus = Bus::new();
        // tlb[cpu] = 0 invalid, else cached page address.
        let tlb: &'static [AtomicU64; 4] = Box::leak(Box::new([const { AtomicU64::new(0) }; 4]));
        struct SimFlush(&'static [AtomicU64; 4], usize);
        impl LocalFlush for SimFlush {
            fn invlpg(&mut self, a: u64) {
                let _ = self.0[self.1].compare_exchange(a, 0, Ordering::AcqRel, Ordering::Acquire);
            }
            fn flush_all(&mut self) {
                self.0[self.1].store(0, Ordering::Release);
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let mut hs = vec![];
        // Responders 2 and 3: fill their "TLB" and answer IPIs.
        for cpu in 2..4usize {
            let (bus, stop) = (bus.clone(), stop.clone());
            hs.push(std::thread::spawn(move || {
                cpu_local::sim_adopt(w, cpu as u32);
                let mut f = SimFlush(tlb, cpu);
                while !stop.load(Ordering::Acquire) {
                    // "Access" the page: refill the translation (a hit in the TLB).
                    tlb[cpu].store(0x7000, Ordering::Release);
                    let bits = bus.pending[cpu].swap(0, Ordering::AcqRel);
                    if bits & (1 << (IpiKind::TlbShootdown.vector() - 0xF0)) != 0 {
                        let was = super::super::preempt::irq_save();
                        sd.handle(&mut f);
                        super::super::preempt::irq_restore(was);
                    }
                    std::thread::yield_now();
                }
            }));
        }
        let violations = Arc::new(Mutex::new(0u32));
        let finished = Arc::new(core::sync::atomic::AtomicU32::new(0));
        let mut inits = vec![];
        for cpu in 0..2usize {
            let (bus, violations, finished) = (bus.clone(), violations.clone(), finished.clone());
            inits.push(std::thread::spawn(move || {
                cpu_local::sim_adopt(w, cpu as u32);
                let mut f = SimFlush(tlb, cpu);
                let mut s = BusSender(bus.clone());
                for _ in 0..150 {
                    tlb[cpu].store(0x7000, Ordering::Release);
                    // Pretend the page was unmapped; shoot it down on all other CPUs.
                    let was = super::super::preempt::irq_save();
                    sd.run(&mut s, &mut f, Request::Page(0x7000), 0b1111, 400_000_000).unwrap();
                    super::super::preempt::irq_restore(was);
                    // Responders refill continuously, so only the *initiator's own* entry and
                    // the ack ordering can be asserted exactly here:
                    if tlb[cpu].load(Ordering::Acquire) != 0 {
                        *violations.lock().unwrap() += 1;
                    }
                }
                // Keep answering the other initiator until it is done too.
                finished.fetch_add(1, Ordering::SeqCst);
                while finished.load(Ordering::SeqCst) < 2 {
                    let was = super::super::preempt::irq_save();
                    sd.service(&mut f);
                    super::super::preempt::irq_restore(was);
                    std::thread::yield_now();
                }
            }));
        }
        for h in inits {
            h.join().unwrap();
        }
        stop.store(true, Ordering::SeqCst);
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(*violations.lock().unwrap(), 0);
        assert_eq!(sd.pending_mask(), 0);
        assert_eq!(sd.stale_mask(), 0);
        assert_eq!(sd.rounds.load(Ordering::SeqCst), 300);
        // Each round targets three remote CPUs.
        assert_eq!(sd.remote_flushes.load(Ordering::SeqCst), 900);
    }

    #[test]
    fn ack_ordering_flush_happens_before_ack() {
        // A target whose flush is slow must keep the initiator waiting: the initiator may not
        // return before the flush ran.
        let w = online(2);
        let sd: &'static Shootdown = Box::leak(Box::new(Shootdown::new()));
        let bus = Bus::new();
        let flushed = Arc::new(AtomicBool::new(false));
        let (b2, f2) = (bus.clone(), flushed.clone());
        let h = std::thread::spawn(move || {
            cpu_local::sim_adopt(w, 1);
            struct Slow(Arc<AtomicBool>);
            impl LocalFlush for Slow {
                fn invlpg(&mut self, _: u64) {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    self.0.store(true, Ordering::SeqCst);
                }
                fn flush_all(&mut self) {}
            }
            loop {
                if b2.pending[1].swap(0, Ordering::AcqRel) != 0 {
                    sd.handle(&mut Slow(f2));
                    return;
                }
                std::thread::yield_now();
            }
        });
        cpu_local::sim_set_cpu(0);
        sd.run(&mut BusSender(bus), &mut Rec::default(), Request::Page(0x3000), 0b10, 400_000_000).unwrap();
        assert!(flushed.load(Ordering::SeqCst), "returned before the remote flush completed");
        h.join().unwrap();
    }

    #[test]
    fn cluster_tlb_plugs_into_the_vm_invalidator_trait() {
        online(2);
        cpu_local::sim_set_cpu(0);
        let sd = Shootdown::new();
        let mut t = ClusterTlb { sd: &sd, sender: BusSender(Bus::new()), local: Rec::default(), targets: 0, spin_limit: 100 };
        t.invalidate_page(0x2000).unwrap();
        t.invalidate_all().unwrap();
        assert_eq!(t.local.pages, vec![0x2000]);
        assert_eq!(t.local.alls, 1);
        assert_eq!(t.invalidate_page(0x0000_8000_0000_0000), Err(TlbError::HardwareFault));
        // A timeout surfaces as "TLB uncertain" to the VM.
        let mut t = ClusterTlb { sd: &sd, sender: BusSender(Bus::new()), local: Rec::default(), targets: 0b10, spin_limit: 100 };
        assert_eq!(t.invalidate_page(0x2000), Err(TlbError::HardwareFault));
    }
}
