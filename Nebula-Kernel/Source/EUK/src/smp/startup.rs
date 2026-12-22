//! Application-processor startup (Mission C5). SPDX-License-Identifier: Apache-2.0
//!
//! Sequence per AP (Intel's universal startup algorithm), strictly one AP at a time so the single
//! trampoline parameter block is never shared:
//!   1. slot `Offline -> Starting`, build the AP's stack/GDT/TSS, write the parameter block
//!   2. INIT IPI, wait 10 ms
//!   3. SIPI (vector = trampoline page), wait 200 us, SIPI again
//!   4. poll the AP's slot until it reports `Online`, bounded by `ack_timeout_us`
//! The trampoline (entry.S, copied to low memory by the BSP) takes the AP from real mode to long
//! mode on the BSP's page tables and calls `euk_ap_main`, which loads the AP's own GDT/TSS and
//! the shared IDT, installs GS, enables its local APIC and FPU, and only then checks in.
//!
//! Failure handling is bounded and cannot corrupt the BSP: a timeout moves the slot
//! `Starting -> Failed` with a compare-exchange. If the AP was merely slow and checks in later,
//! its own `Starting -> Online` compare-exchange fails and it parks itself (`cli; hlt`) without
//! touching shared state. A parked or failed CPU is sent INIT again so it returns to the
//! wait-for-SIPI state. The BSP carries on with the remaining CPUs.
use super::cpu_local::{self, CpuState};
use super::topology::Topology;
use super::{CpuId, MAX_CPUS, SmpError};

/// Physical address of the trampoline page (below 1 MiB, page aligned).
pub const TRAMPOLINE_BASE: u64 = 0x8000;
/// Separate writable/NX identity page for the AP parameter block.
pub const PARAM_BASE: u64 = 0x9000;
pub const TRAMPOLINE_REGION_LEN: u64 = 0x2000;
pub const SIPI_VECTOR: u8 = (TRAMPOLINE_BASE >> 12) as u8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub init_delay_us: u64,
    pub sipi_gap_us: u64,
    pub ack_timeout_us: u64,
}

impl Timeouts {
    pub const DEFAULT: Self = Self {
        init_delay_us: 10_000,
        sipi_gap_us: 200,
        ack_timeout_us: 500_000,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartError {
    /// Slot was neither `Offline` (first start) nor `Stopped` (restart).
    BadState,
    Prepare(SmpError),
    Ipi(SmpError),
    Delay(SmpError),
    Clock(SmpError),
    Timeout,
}

pub trait Platform {
    /// Release the preparation guard for a stopped AP. Must not overwrite AP memory;
    /// the startup path sends INIT before rebuilding its stack/GDT/TSS.
    fn reset_stopped(&mut self, _cpu: CpuId, _apic_id: u32) -> Result<(), SmpError> {
        Ok(())
    }
    /// Builds everything the AP needs before it runs (stack, GDT/TSS, trampoline parameters).
    fn prepare(&mut self, cpu: CpuId, apic_id: u32) -> Result<(), SmpError>;
    fn send_init(&mut self, apic_id: u32) -> Result<(), SmpError>;
    fn send_sipi(&mut self, apic_id: u32, vector: u8) -> Result<(), SmpError>;
    fn delay_us(&mut self, us: u64) -> Result<(), SmpError>;
    fn now_us(&mut self) -> Result<u64, SmpError>;
}

/// Marks a started AP failed and sends INIT so it cannot continue with stale parameters.
/// A concurrent successful check-in wins; this helper must never overwrite `Online`.
fn fail_started<P: Platform>(
    p: &mut P,
    slot: &cpu_local::CpuLocal,
    apic_id: u32,
    error: StartError,
) -> Result<(), StartError> {
    if slot.transition(CpuState::Starting, CpuState::Failed) {
        let _ = p.send_init(apic_id);
        Err(error)
    } else if slot.state() == CpuState::Online {
        Ok(())
    } else {
        Err(StartError::BadState)
    }
}

/// Starts one AP from Offline, or safely restarts one from Stopped. Ok means it checked in.
pub fn start_ap<P: Platform>(
    p: &mut P,
    cpu: CpuId,
    apic_id: u32,
    t: &Timeouts,
) -> Result<(), StartError> {
    if cpu == 0 {
        return Err(StartError::BadState); // the BSP is never "started"
    }
    let slot = cpu_local::cpu(cpu).ok_or(StartError::Prepare(SmpError::BadCpu))?;
    let previous = slot.state();
    let restarting = match previous {
        CpuState::Offline => false,
        CpuState::Stopped => true,
        _ => return Err(StartError::BadState),
    };
    if !slot.transition(previous, CpuState::Starting) {
        return Err(StartError::BadState);
    }
    let fail = |slot: &cpu_local::CpuLocal, e: StartError| {
        slot.state.store(
            CpuState::Failed as u8,
            core::sync::atomic::Ordering::Release,
        );
        Err(e)
    };
    if restarting {
        if let Err(e) = p.reset_stopped(cpu, apic_id) {
            let _ = slot.transition(CpuState::Starting, CpuState::Stopped);
            return Err(StartError::Prepare(e));
        }
        // The AP may still be executing its stop-handler HLT loop on the old stack.
        // INIT must reset that execution context before any stack/GDT/TSS memory is reused.
        if let Err(e) = p.send_init(apic_id) {
            return fail(slot, StartError::Ipi(e));
        }
        if let Err(e) = p.delay_us(t.init_delay_us) {
            return fail_started(p, slot, apic_id, StartError::Delay(e));
        }
        if let Err(e) = p.prepare(cpu, apic_id) {
            return fail(slot, StartError::Prepare(e));
        }
    } else {
        if let Err(e) = p.prepare(cpu, apic_id) {
            return fail(slot, StartError::Prepare(e));
        }
        if let Err(e) = p.send_init(apic_id) {
            return fail(slot, StartError::Ipi(e));
        }
        if let Err(e) = p.delay_us(t.init_delay_us) {
            return fail_started(p, slot, apic_id, StartError::Delay(e));
        }
    }
    for i in 0..2 {
        if let Err(e) = p.send_sipi(apic_id, SIPI_VECTOR) {
            return fail_started(p, slot, apic_id, StartError::Ipi(e));
        }
        if i == 0 {
            if let Err(e) = p.delay_us(t.sipi_gap_us) {
                return fail_started(p, slot, apic_id, StartError::Delay(e));
            }
        }
    }
    let start = match p.now_us() {
        Ok(now) => now,
        Err(e) => return fail_started(p, slot, apic_id, StartError::Clock(e)),
    };
    loop {
        if slot.state() == CpuState::Online {
            return Ok(());
        }
        let now = match p.now_us() {
            Ok(now) => now,
            Err(e) => return fail_started(p, slot, apic_id, StartError::Clock(e)),
        };
        if now.saturating_sub(start) >= t.ack_timeout_us {
            break;
        }
        core::hint::spin_loop();
    }
    fail_started(p, slot, apic_id, StartError::Timeout)
}

/// AP side: reports that this CPU is up. False means the BSP already gave up on it (the CPU
/// must park without touching anything shared).
pub fn ap_checkin(cpu: CpuId) -> bool {
    cpu_local::cpu(cpu).is_some_and(|s| s.transition(CpuState::Starting, CpuState::Online))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub attempted: u32,
    pub online: u32,
    pub failed: u32,
    pub errors: [Option<StartError>; MAX_CPUS],
}

/// Starts every non-boot CPU of `topo`, sequentially. Failures are recorded, never fatal.
pub fn start_all<P: Platform>(p: &mut P, topo: &Topology, t: &Timeouts) -> Report {
    let mut r = Report {
        attempted: 0,
        online: 0,
        failed: 0,
        errors: [None; MAX_CPUS],
    };
    for (i, c) in topo.cpus().iter().enumerate().skip(1) {
        r.attempted += 1;
        match start_ap(p, i as CpuId, c.apic_id, t) {
            Ok(()) => r.online += 1,
            Err(e) => {
                r.failed += 1;
                r.errors[i] = Some(e);
            }
        }
    }
    r
}

/// True if `[base, base+len)` lies inside a single available region of the firmware map.
/// `regions` is `(start, end_exclusive, available)`.
pub fn region_available(regions: &[(u64, u64, bool)], base: u64, len: u64) -> bool {
    let Some(end) = base.checked_add(len) else {
        return false;
    };
    regions
        .iter()
        .any(|&(s, e, ok)| ok && s <= base && end <= e)
        && !regions.iter().any(|&(s, e, ok)| !ok && s < end && base < e)
}

// --- hardware platform ---------------------------------------------------------------------

#[cfg(all(target_arch = "x86_64", not(test)))]
mod hw {
    use super::*;
    use crate::smp::local_apic::{self, Delivery, Target};
    use crate::smp::timer;
    use core::sync::atomic::{AtomicUsize, Ordering};

    unsafe extern "C" {
        static ap_tramp_start: u8;
        static ap_tramp_end: u8;
    }

    #[repr(C)]
    struct Params {
        cr3: u32,
        cpu: u32,
        stack: u64,
    }

    /// Hook called on an AP after it is online; never returns.
    static AP_MAIN: AtomicUsize = AtomicUsize::new(0);

    pub fn set_ap_main(f: fn(CpuId) -> !) {
        AP_MAIN.store(f as usize, Ordering::Release);
    }

    /// Copies the trampoline into the low page and verifies the copy.
    ///
    /// # Safety
    /// Ring 0. The code page at `TRAMPOLINE_BASE` must be free RAM and identity mapped; the
    /// separate `PARAM_BASE` page must be writable/NX and identity mapped. No AP may be running.
    pub unsafe fn install_trampoline() -> Result<(), SmpError> {
        let start = &raw const ap_tramp_start as usize;
        let end = &raw const ap_tramp_end as usize;
        let len = end.checked_sub(start).ok_or(SmpError::Hardware)?;
        if len == 0 || len > 4096 {
            return Err(SmpError::Hardware);
        }
        let dst = TRAMPOLINE_BASE as *mut u8;
        // SAFETY: caller contract reserves both pages. Zero the executable page tail and
        // writable parameter page before copying the trampoline code.
        unsafe {
            core::ptr::write_bytes(dst, 0, 4096);
            core::ptr::write_bytes(PARAM_BASE as *mut u8, 0, 4096);
            core::ptr::copy_nonoverlapping(start as *const u8, dst, len);
            for i in 0..len {
                if core::ptr::read_volatile(dst.add(i)) != *(start as *const u8).add(i) {
                    return Err(SmpError::Hardware);
                }
            }
        }
        Ok(())
    }

    pub struct HwPlatform {
        pub map_limit: u64,
    }

    fn read_cr3() -> u64 {
        let v: u64;
        // SAFETY: reading CR3 is side-effect free in ring 0.
        unsafe {
            core::arch::asm!("mov {}, cr3", out(reg) v, options(nomem, nostack, preserves_flags))
        };
        v
    }

    impl Platform for HwPlatform {
        fn reset_stopped(&mut self, cpu: CpuId, _apic_id: u32) -> Result<(), SmpError> {
            cpu_local::reset_prepared_ap(cpu)
        }
        fn prepare(&mut self, cpu: CpuId, apic_id: u32) -> Result<(), SmpError> {
            let top = cpu_local::prepare_ap(cpu, apic_id, self.map_limit)?;
            let cr3 = u32::try_from(read_cr3() & 0x000F_FFFF_FFFF_F000)
                .map_err(|_| SmpError::Hardware)?;
            let p = Params {
                cr3,
                cpu,
                stack: top,
            };
            // SAFETY: the trampoline page was installed; no AP is reading the block (one AP at a
            // time, the previous one checked in after it finished with the block).
            unsafe {
                core::ptr::write_volatile(PARAM_BASE as *mut Params, p);
            }
            Ok(())
        }
        fn send_init(&mut self, apic_id: u32) -> Result<(), SmpError> {
            local_apic::hw()?.send_ipi(Delivery::Init, Target::Apic(apic_id))
        }
        fn send_sipi(&mut self, apic_id: u32, vector: u8) -> Result<(), SmpError> {
            local_apic::hw()?.send_ipi(Delivery::Startup(vector), Target::Apic(apic_id))
        }
        fn delay_us(&mut self, us: u64) -> Result<(), SmpError> {
            timer::delay_us(us)
        }
        fn now_us(&mut self) -> Result<u64, SmpError> {
            timer::now_us().ok_or(SmpError::Hardware)
        }
    }

    fn park() -> ! {
        loop {
            // SAFETY: halting is always valid in ring 0.
            unsafe { core::arch::asm!("cli", "hlt", options(nomem, nostack)) };
        }
    }

    /// First Rust code on an AP (called by the trampoline on the AP's boot stack, IF=0).
    #[unsafe(no_mangle)]
    pub extern "C" fn euk_ap_main(cpu: u32) -> ! {
        let Some(slot) = cpu_local::cpu(cpu) else {
            park()
        };
        let bad = |slot: &cpu_local::CpuLocal| -> ! {
            slot.transition(CpuState::Starting, CpuState::Failed);
            park()
        };
        // SAFETY: called once on this CPU by the trampoline, ring 0, IF=0, BSP prepared slot.
        if unsafe { cpu_local::load_this_cpu(cpu) }.is_err() {
            bad(slot);
        }
        // The AP enters on the BSP's kernel page tables; publish that root before check-in.
        slot.set_active_cr3(read_cr3() & 0x000F_FFFF_FFFF_F000);
        let (Some(mode), base) = (local_apic::hw_mode(), local_apic::DEFAULT_APIC_BASE) else {
            bad(slot)
        };
        // SAFETY: same mode/base as the BSP; IDT is loaded (spurious gate present).
        match unsafe { local_apic::init_this_cpu(mode, base, false) } {
            Ok(id) if id == slot.apic() => {}
            _ => bad(slot),
        }
        // SAFETY: ring 0, IF=0.
        if unsafe { crate::smp::fpu::init_this_cpu() }.is_err() {
            bad(slot);
        }
        if !ap_checkin(cpu) {
            park(); // BSP gave up on us: touch nothing else
        }
        let hook = AP_MAIN.load(Ordering::Acquire);
        if hook != 0 {
            // SAFETY: only `set_ap_main` stores here, with a valid `fn(CpuId) -> !`.
            let f: fn(CpuId) -> ! = unsafe { core::mem::transmute(hook) };
            f(cpu)
        }
        loop {
            // SAFETY: idle; interrupts wake it.
            unsafe { core::arch::asm!("sti", "hlt", options(nomem, nostack)) };
        }
    }
}

#[cfg(all(target_arch = "x86_64", not(test)))]
pub use hw::{HwPlatform, install_trampoline, set_ap_main};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acpi::madt::CpuEntry;
    use crate::apic::Mode;
    use core::sync::atomic::Ordering;

    #[derive(Clone, Copy, PartialEq)]
    enum Behaviour {
        /// Online after this many SIPIs.
        OnlineAfter(u32),
        Dead,
        /// Checks in this many microseconds after the first SIPI.
        LateByUs(u64),
        IpiError,
    }

    struct Mock {
        now: u64,
        sipis: [u32; 8],
        inits: Vec<u32>,
        behaviour: [Behaviour; 8],
        late_at: [Option<u64>; 8],
        prepared: Vec<CpuId>,
        resets: Vec<CpuId>,
        events: Vec<&'static str>,
        fail_reset: Option<CpuId>,
        fail_prepare: Option<CpuId>,
        fail_second_sipi: Option<CpuId>,
        delay_error: bool,
        clock_error: bool,
        late_checkin_result: [Option<bool>; 8],
    }

    impl Mock {
        fn new() -> Self {
            Self {
                now: 0,
                sipis: [0; 8],
                inits: vec![],
                behaviour: [Behaviour::OnlineAfter(1); 8],
                late_at: [None; 8],
                prepared: vec![],
                resets: vec![],
                events: vec![],
                fail_reset: None,
                fail_prepare: None,
                fail_second_sipi: None,
                delay_error: false,
                clock_error: false,
                late_checkin_result: [None; 8],
            }
        }
        fn cpu_of(apic: u32) -> CpuId {
            apic // tests use apic id == cpu index
        }
        fn tick_aps(&mut self) {
            for cpu in 1..8u32 {
                if let Some(t) = self.late_at[cpu as usize] {
                    if self.now >= t && self.late_checkin_result[cpu as usize].is_none() {
                        self.late_checkin_result[cpu as usize] = Some(ap_checkin(cpu));
                    }
                }
            }
        }
    }

    impl Platform for Mock {
        fn reset_stopped(&mut self, cpu: CpuId, _apic: u32) -> Result<(), SmpError> {
            if self.fail_reset == Some(cpu) {
                return Err(SmpError::Hardware);
            }
            self.resets.push(cpu);
            self.events.push("reset");
            Ok(())
        }
        fn prepare(&mut self, cpu: CpuId, _apic: u32) -> Result<(), SmpError> {
            if self.fail_prepare == Some(cpu) {
                return Err(SmpError::Hardware);
            }
            self.prepared.push(cpu);
            self.events.push("prepare");
            Ok(())
        }
        fn send_init(&mut self, apic: u32) -> Result<(), SmpError> {
            if self.behaviour[apic as usize] == Behaviour::IpiError {
                return Err(SmpError::Timeout);
            }
            self.inits.push(apic);
            self.events.push("init");
            Ok(())
        }
        fn send_sipi(&mut self, apic: u32, v: u8) -> Result<(), SmpError> {
            assert_eq!(v, 0x08);
            let i = apic as usize;
            self.sipis[i] += 1;
            self.events.push("sipi");
            match self.behaviour[i] {
                Behaviour::OnlineAfter(n) if self.sipis[i] == n => {
                    assert!(ap_checkin(Self::cpu_of(apic)));
                }
                Behaviour::LateByUs(d) if self.sipis[i] == 1 => {
                    self.late_at[i] = Some(self.now + d)
                }
                _ => {}
            }
            if self.fail_second_sipi == Some(apic) && self.sipis[i] == 2 {
                return Err(SmpError::Timeout);
            }
            Ok(())
        }
        fn delay_us(&mut self, us: u64) -> Result<(), SmpError> {
            if self.delay_error {
                return Err(SmpError::Hardware);
            }
            self.now += us;
            self.tick_aps();
            Ok(())
        }
        fn now_us(&mut self) -> Result<u64, SmpError> {
            if self.clock_error {
                return Err(SmpError::Hardware);
            }
            self.now += 50;
            self.tick_aps();
            Ok(self.now)
        }
    }

    fn topo(n: u32) -> Topology {
        let e: Vec<_> = (0..n)
            .map(|i| CpuEntry {
                acpi_id: i,
                apic_id: i,
                enabled: true,
                online_capable: false,
                x2apic: false,
            })
            .collect();
        Topology::build(&e, 0xFEE0_0000, 0, Mode::XApic, 8).unwrap()
    }

    #[test]
    fn four_cpus_come_online_and_are_counted() {
        let mut m = Mock::new();
        let r = start_all(&mut m, &topo(4), &Timeouts::DEFAULT);
        assert_eq!((r.attempted, r.online, r.failed), (3, 3, 0));
        assert_eq!(m.prepared, vec![1, 2, 3]);
        assert_eq!(cpu_local::cpu(2).unwrap().state(), CpuState::Online);
        assert_eq!(m.inits, vec![1, 2, 3], "exactly one INIT per AP on success");
        assert_eq!(m.sipis[1..4], [2, 2, 2], "two SIPIs per AP");
    }

    #[test]
    fn stopped_ap_restarts_only_after_platform_rearm_and_checks_in() {
        let mut m = Mock::new();
        cpu_local::cpu(1)
            .unwrap()
            .state
            .store(CpuState::Stopped as u8, Ordering::Release);
        assert_eq!(start_ap(&mut m, 1, 1, &Timeouts::DEFAULT), Ok(()));
        assert_eq!(m.resets, vec![1]);
        assert_eq!(m.prepared, vec![1]);
        assert_eq!(m.events, vec!["reset", "init", "prepare", "sipi", "sipi"]);
        assert_eq!(cpu_local::cpu(1).unwrap().state(), CpuState::Online);
    }

    #[test]
    fn stopped_ap_rearm_failure_leaves_it_stopped_without_sending_ipis() {
        let mut m = Mock::new();
        m.fail_reset = Some(1);
        cpu_local::cpu(1)
            .unwrap()
            .state
            .store(CpuState::Stopped as u8, Ordering::Release);
        assert_eq!(
            start_ap(&mut m, 1, 1, &Timeouts::DEFAULT),
            Err(StartError::Prepare(SmpError::Hardware))
        );
        assert_eq!(cpu_local::cpu(1).unwrap().state(), CpuState::Stopped);
        assert!(m.inits.is_empty());
        assert!(m.sipis.iter().all(|count| *count == 0));
    }

    #[test]
    fn timer_delay_failure_aborts_and_resets_started_ap() {
        let mut m = Mock::new();
        m.delay_error = true;
        assert_eq!(
            start_ap(&mut m, 1, 1, &Timeouts::DEFAULT),
            Err(StartError::Delay(SmpError::Hardware))
        );
        assert_eq!(cpu_local::cpu(1).unwrap().state(), CpuState::Failed);
        assert_eq!(
            m.inits,
            vec![1, 1],
            "failed timing resets the AP after INIT"
        );
        assert_eq!(m.sipis[1], 0, "no SIPI is sent without the INIT delay");
    }

    #[test]
    fn missing_clock_aborts_and_resets_started_ap() {
        let mut m = Mock::new();
        m.behaviour[1] = Behaviour::Dead;
        m.clock_error = true;
        assert_eq!(
            start_ap(&mut m, 1, 1, &Timeouts::DEFAULT),
            Err(StartError::Clock(SmpError::Hardware))
        );
        assert_eq!(cpu_local::cpu(1).unwrap().state(), CpuState::Failed);
        assert_eq!(m.inits, vec![1, 1], "failed clock resets the AP");
    }

    #[test]
    fn failed_second_sipi_never_overwrites_a_successful_checkin() {
        let mut m = Mock::new();
        m.fail_second_sipi = Some(1);
        assert_eq!(start_ap(&mut m, 1, 1, &Timeouts::DEFAULT), Ok(()));
        assert_eq!(cpu_local::cpu(1).unwrap().state(), CpuState::Online);
    }

    #[test]
    fn second_sipi_rescues_an_ap_that_missed_the_first() {
        let mut m = Mock::new();
        m.behaviour[1] = Behaviour::OnlineAfter(2);
        let r = start_all(&mut m, &topo(2), &Timeouts::DEFAULT);
        assert_eq!(r.online, 1);
    }

    #[test]
    fn dead_ap_times_out_bounded_and_is_parked() {
        let mut m = Mock::new();
        m.behaviour[2] = Behaviour::Dead;
        let r = start_all(&mut m, &topo(4), &Timeouts::DEFAULT);
        assert_eq!((r.online, r.failed), (2, 1));
        assert_eq!(r.errors[2], Some(StartError::Timeout));
        assert_eq!(cpu_local::cpu(2).unwrap().state(), CpuState::Failed);
        assert_eq!(
            m.inits.iter().filter(|&&a| a == 2).count(),
            2,
            "second INIT parks it"
        );
        assert!(
            m.now < 10_000 + 200 + 600_000 + 3 * 20_000,
            "total time is bounded: {}",
            m.now
        );
        assert_eq!(
            cpu_local::cpu(3).unwrap().state(),
            CpuState::Online,
            "later CPUs still start"
        );
        assert_eq!(
            cpu_local::cpu(0).unwrap().state(),
            CpuState::Offline,
            "BSP slot untouched"
        );
    }

    #[test]
    fn late_ap_cannot_come_online_after_timeout() {
        let mut m = Mock::new();
        m.behaviour[1] = Behaviour::LateByUs(2_000_000);
        let t = Timeouts {
            ack_timeout_us: 100_000,
            ..Timeouts::DEFAULT
        };
        let r = start_all(&mut m, &topo(2), &t);
        assert_eq!(r.errors[1], Some(StartError::Timeout));
        // Time passes; the AP finally tries to check in:
        m.now += 3_000_000;
        m.tick_aps();
        assert_eq!(
            m.late_checkin_result[1],
            Some(false),
            "late check-in is refused"
        );
        assert_eq!(cpu_local::cpu(1).unwrap().state(), CpuState::Failed);
        assert_eq!(cpu_local::online_count(), 0);
    }

    #[test]
    fn ap_that_checks_in_at_the_last_moment_counts_as_online() {
        let mut m = Mock::new();
        // Becomes online between the final poll and the failure transition.
        m.behaviour[1] = Behaviour::LateByUs(100_000);
        let t = Timeouts {
            ack_timeout_us: 100_000,
            ..Timeouts::DEFAULT
        };
        let r = start_all(&mut m, &topo(2), &t);
        assert!(r.errors[1].is_none() || r.errors[1] == Some(StartError::Timeout));
        let st = cpu_local::cpu(1).unwrap().state();
        assert!(st == CpuState::Online || st == CpuState::Failed);
        assert_eq!(
            r.online == 1,
            st == CpuState::Online,
            "report always matches slot state"
        );
    }

    #[test]
    fn prepare_and_ipi_errors_fail_only_that_cpu() {
        let mut m = Mock::new();
        m.fail_prepare = Some(1);
        m.behaviour[2] = Behaviour::IpiError;
        let r = start_all(&mut m, &topo(4), &Timeouts::DEFAULT);
        assert_eq!(r.errors[1], Some(StartError::Prepare(SmpError::Hardware)));
        assert_eq!(r.errors[2], Some(StartError::Ipi(SmpError::Timeout)));
        assert_eq!(r.online, 1);
        assert!(
            m.inits.is_empty() || !m.inits.contains(&1),
            "no IPI is sent after a failed prepare"
        );
    }

    #[test]
    fn cannot_start_bsp_or_twice() {
        let mut m = Mock::new();
        assert_eq!(
            start_ap(&mut m, 0, 0, &Timeouts::DEFAULT),
            Err(StartError::BadState)
        );
        assert!(start_ap(&mut m, 1, 1, &Timeouts::DEFAULT).is_ok());
        assert_eq!(
            start_ap(&mut m, 1, 1, &Timeouts::DEFAULT),
            Err(StartError::BadState)
        );
        assert_eq!(m.sipis[1], 2, "no SIPI for an already-running CPU");
    }

    #[test]
    fn checkin_only_from_starting() {
        let s = cpu_local::cpu(5).unwrap();
        assert!(!ap_checkin(5), "offline CPU cannot check in");
        s.state.store(CpuState::Starting as u8, Ordering::SeqCst);
        assert!(ap_checkin(5));
        assert!(!ap_checkin(5), "only once");
        assert!(!ap_checkin(99));
    }

    #[test]
    fn trampoline_region_checks() {
        let map = [
            (0, 0x9_FC00, true),
            (0x9_FC00, 0x10_0000, false),
            (0x10_0000, 1 << 30, true),
        ];
        assert!(region_available(&map, 0x8000, 0x1000));
        assert!(
            !region_available(&map, 0x9_F000, 0x2000),
            "crosses into reserved"
        );
        assert!(
            !region_available(&[(0, 0x8800, true)], 0x8000, 0x1000),
            "too short"
        );
        let hole = [(0, 0x10_0000, true), (0x8000, 0x9000, false)];
        assert!(
            !region_available(&hole, 0x8000, 0x1000),
            "reserved hole inside"
        );
        assert!(!region_available(&map, u64::MAX - 10, 0x1000), "overflow");
        assert_eq!(SIPI_VECTOR, 8);
    }
}
