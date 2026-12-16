//! TSC / per-CPU local-APIC timer (Mission C5). SPDX-License-Identifier: Apache-2.0
//!
//! * The TSC is calibrated once, on the BSP, against PIT channel 2 (a gated one-shot that does
//!   not need interrupts). It gives `delay_us` / `now_us` for AP startup timeouts.
//! * The local-APIC timer frequency is calibrated the same way, on the BSP, in divide-by-16
//!   mode. All CPUs of one package share the bus clock, so APs reuse the result; each CPU then
//!   programs its *own* LAPIC timer in periodic mode on vector `LAPIC_TIMER_VECTOR`.
//! * The tick handler does time accounting only: it bumps the per-CPU tick counters and, once
//!   per scheduling slice, sets `need_resched` (the scheduler consumes it at a preemption point).
//!
//! Calibration results are range-checked; an implausible measurement is an error, never a
//! silently wrong period.
use super::SmpError;
use super::cpu_local;
use super::local_apic::{self, ApicAccess, Lapic, REG_TIMER_DIV, REG_TIMER_INIT};
use crate::apic::REG_LVT_TIMER;
use crate::irq::LAPIC_TIMER_VECTOR;
use core::sync::atomic::{AtomicU64, Ordering};

pub const DIVIDE_BY_16: u32 = 0x3;
pub const DIVIDER: u64 = 16;
pub const LVT_PERIODIC: u32 = 1 << 17;
pub const LVT_MASKED: u32 = 1 << 16;
/// Scheduler tick period.
pub const TICK_PERIOD_US: u64 = 1_000;
/// Ticks per scheduling slice.
pub const SLICE_TICKS: u64 = 10;
pub const PIT_HZ: u64 = 1_193_182;
/// Calibration window.
pub const CAL_MS: u64 = 10;

static TSC_KHZ: AtomicU64 = AtomicU64::new(0);
static LAPIC_KHZ: AtomicU64 = AtomicU64::new(0);

/// Converts a counter delta over `window_us` into kHz; None if it would not be plausible.
pub fn khz_from_delta(delta: u64, window_us: u64, min_khz: u64, max_khz: u64) -> Option<u64> {
    if window_us == 0 || delta == 0 {
        return None;
    }
    // khz = delta / window_ms = delta * 1000 / window_us
    let khz = delta.checked_mul(1000)? / window_us;
    (min_khz..=max_khz).contains(&khz).then_some(khz)
}

pub const TSC_KHZ_RANGE: (u64, u64) = (100_000, 10_000_000);
pub const LAPIC_KHZ_RANGE: (u64, u64) = (1_000, 500_000_000);

/// PIT reload value for a window of `ms` milliseconds.
pub fn pit_count_for_ms(ms: u64) -> Option<u16> {
    let c = PIT_HZ.checked_mul(ms)? / 1000;
    u16::try_from(c).ok().filter(|&c| c != 0)
}

/// Initial-count register value for a periodic tick of `period_us`, given the calibrated
/// divide-by-16 frequency.
pub fn initial_count(lapic_khz: u64, period_us: u64) -> Result<u32, SmpError> {
    let n = lapic_khz
        .checked_mul(period_us)
        .ok_or(SmpError::Unsupported)?
        / 1000;
    if n < 16 {
        return Err(SmpError::Unsupported);
    }
    u32::try_from(n).map_err(|_| SmpError::Unsupported)
}

pub fn tsc_khz() -> u64 {
    TSC_KHZ.load(Ordering::Acquire)
}
pub fn lapic_khz() -> u64 {
    LAPIC_KHZ.load(Ordering::Acquire)
}

/// Microseconds corresponding to a TSC delta; None before calibration.
pub fn tsc_to_us(delta: u64) -> Option<u64> {
    let khz = tsc_khz();
    (khz != 0).then(|| (delta as u128 * 1000 / khz as u128) as u64)
}

/// `us` microseconds in TSC ticks, saturating.
pub fn us_to_tsc(us: u64) -> Option<u64> {
    let khz = tsc_khz();
    (khz != 0).then(|| (us as u128 * khz as u128 / 1000).min(u64::MAX as u128) as u64)
}

// --- time accounting (runs in the tick interrupt) --------------------------------------------

/// Accounts one tick on the calling CPU. Returns true if the slice expired (need_resched set).
pub fn account_tick() -> bool {
    let c = cpu_local::current();
    c.timer_ticks.fetch_add(1, Ordering::AcqRel);
    let n = c.sched_ticks.fetch_add(1, Ordering::AcqRel) + 1;
    if n % SLICE_TICKS == 0 {
        c.need_resched.store(true, Ordering::Release);
        true
    } else {
        false
    }
}

static TICK_HOOK: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// Registers a function run in every tick interrupt on every CPU (after accounting, before
/// EOI). It runs in interrupt context: it must not block and may only take locks that are
/// always taken with interrupts disabled (`TicketLock` is). Used by the scheduler and the
/// interrupt-context lock test.
pub fn set_tick_hook(f: fn()) {
    TICK_HOOK.store(f as usize, Ordering::Release);
}

/// Removes the interrupt-context hook after the SMP stress tests have completed.
#[cfg(euk_k3_runtime)]
pub fn clear_tick_hook() {
    TICK_HOOK.store(0, Ordering::Release);
}

/// Tick interrupt body: accounting, tick hook, end-of-interrupt. Called from `ipi::dispatch`.
pub fn handle_tick() {
    account_tick();
    let h = TICK_HOOK.load(Ordering::Acquire);
    if h != 0 {
        // SAFETY: only `set_tick_hook` stores here, always a valid `fn()`.
        let f: fn() = unsafe { core::mem::transmute(h) };
        f();
    }
    if let Ok(mut a) = local_apic::hw() {
        a.eoi();
    }
}

/// Programs a periodic timer on `apic` (any access implementation).
pub fn program_periodic<A: ApicAccess>(apic: &mut Lapic<A>, count: u32) -> Result<(), SmpError> {
    if count == 0 {
        return Err(SmpError::Unsupported);
    }
    apic.write(REG_TIMER_DIV, DIVIDE_BY_16);
    apic.write(REG_LVT_TIMER, LVT_PERIODIC | LAPIC_TIMER_VECTOR as u32);
    apic.write(REG_TIMER_INIT, count);
    Ok(())
}

pub fn stop_timer<A: ApicAccess>(apic: &mut Lapic<A>) {
    apic.write(REG_LVT_TIMER, LVT_MASKED);
    apic.write(REG_TIMER_INIT, 0);
}

// --- hardware ---------------------------------------------------------------------------------

#[cfg(all(target_arch = "x86_64", not(test)))]
mod hw {
    use super::*;

    fn rdtsc() -> u64 {
        let (lo, hi): (u32, u32);
        // SAFETY: rdtsc has no memory effects.
        unsafe {
            core::arch::asm!("rdtsc", out("eax") lo, out("edx") hi, options(nomem, nostack, preserves_flags))
        };
        (hi as u64) << 32 | lo as u64
    }
    unsafe fn outb(port: u16, v: u8) {
        // SAFETY: caller contract.
        unsafe {
            core::arch::asm!("out dx, al", in("dx") port, in("al") v, options(nomem, nostack, preserves_flags))
        };
    }
    unsafe fn inb(port: u16) -> u8 {
        let v: u8;
        // SAFETY: caller contract.
        unsafe {
            core::arch::asm!("in al, dx", in("dx") port, out("al") v, options(nomem, nostack, preserves_flags))
        };
        v
    }

    /// Runs one PIT channel-2 window of `CAL_MS`, calling `sample` at its start and end; returns
    /// false if the PIT never signalled (no PIT / broken).
    ///
    /// # Safety
    /// Ring 0, interrupts disabled (calibration must not be stretched by an interrupt).
    unsafe fn pit_window(mut sample: impl FnMut() -> u64) -> Option<(u64, u64)> {
        let count = pit_count_for_ms(CAL_MS)?;
        // SAFETY: standard PC ports; gate off, program mode 0 on channel 2, gate on.
        unsafe {
            let p61 = inb(0x61);
            outb(0x61, p61 & !0x03); // gate low, speaker off
            outb(0x43, 0xB0); // ch2, lobyte/hibyte, mode 0, binary
            outb(0x42, count as u8);
            outb(0x42, (count >> 8) as u8);
            outb(0x61, (p61 & !0x02) | 0x01); // gate high: counting starts
            let start = sample();
            let mut spins = 0u64;
            while inb(0x61) & 0x20 == 0 {
                spins += 1;
                if spins > 500_000_000 {
                    outb(0x61, p61 & !0x03);
                    return None;
                }
                core::hint::spin_loop();
            }
            let end = sample();
            outb(0x61, p61 & !0x03);
            Some((start, end))
        }
    }

    /// Calibrates the TSC.
    ///
    /// # Safety
    /// Ring 0, interrupts disabled.
    pub unsafe fn calibrate_tsc() -> Result<u64, SmpError> {
        // SAFETY: forwarded.
        let (s, e) = unsafe { pit_window(rdtsc) }.ok_or(SmpError::Timeout)?;
        let khz = khz_from_delta(
            e.wrapping_sub(s),
            CAL_MS * 1000,
            TSC_KHZ_RANGE.0,
            TSC_KHZ_RANGE.1,
        )
        .ok_or(SmpError::Hardware)?;
        TSC_KHZ.store(khz, Ordering::Release);
        Ok(khz)
    }

    /// Calibrates the LAPIC timer (divide-by-16) on the calling CPU's APIC.
    ///
    /// # Safety
    /// Ring 0, interrupts disabled, LAPIC initialised.
    pub unsafe fn calibrate_lapic() -> Result<u64, SmpError> {
        let mut a = local_apic::hw()?;
        a.write(REG_TIMER_DIV, DIVIDE_BY_16);
        a.write(REG_LVT_TIMER, LVT_MASKED);
        a.write(REG_TIMER_INIT, u32::MAX);
        let r = {
            let mut cur = || {
                (u32::MAX
                    - local_apic::hw()
                        .map(|mut x| x.read(local_apic::REG_TIMER_CUR))
                        .unwrap_or(0)) as u64
            };
            // SAFETY: forwarded.
            unsafe { pit_window(&mut cur) }
        };
        stop_timer(&mut a);
        let (s, e) = r.ok_or(SmpError::Timeout)?;
        let khz = khz_from_delta(
            e.wrapping_sub(s),
            CAL_MS * 1000,
            LAPIC_KHZ_RANGE.0,
            LAPIC_KHZ_RANGE.1,
        )
        .ok_or(SmpError::Hardware)?;
        LAPIC_KHZ.store(khz, Ordering::Release);
        Ok(khz)
    }

    pub fn now_tsc() -> u64 {
        rdtsc()
    }
}

#[cfg(all(target_arch = "x86_64", not(test)))]
pub use hw::{calibrate_lapic, calibrate_tsc, now_tsc};

/// Monotonic microseconds since TSC zero; None before calibration.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn now_us() -> Option<u64> {
    tsc_to_us(now_tsc())
}

/// Busy-waits `us` microseconds (TSC based). Error before calibration.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn delay_us(us: u64) -> Result<(), SmpError> {
    let ticks = us_to_tsc(us).ok_or(SmpError::InvalidState)?;
    let start = now_tsc();
    while now_tsc().wrapping_sub(start) < ticks {
        core::hint::spin_loop();
    }
    Ok(())
}

/// Starts this CPU's periodic scheduler tick.
pub fn start_this_cpu() -> Result<(), SmpError> {
    let count = initial_count(lapic_khz(), TICK_PERIOD_US)?;
    let mut a = local_apic::hw()?;
    program_periodic(&mut a, count)
}

/// Masks the calling CPU's local-APIC timer and clears its initial count.
#[cfg(euk_k3_runtime)]
pub fn stop_this_cpu() -> Result<(), SmpError> {
    let mut a = local_apic::hw()?;
    stop_timer(&mut a);
    Ok(())
}

#[cfg(test)]
pub fn set_sim_calibration(tsc: u64, lapic: u64) {
    TSC_KHZ.store(tsc, Ordering::SeqCst);
    LAPIC_KHZ.store(lapic, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::local_apic::fake::FakeApic;
    use super::*;
    use crate::apic::Mode;

    #[test]
    fn calibration_math_and_range_checks() {
        // 2.5 GHz over 10 ms
        assert_eq!(
            khz_from_delta(25_000_000, 10_000, 100_000, 10_000_000),
            Some(2_500_000)
        );
        assert_eq!(khz_from_delta(0, 10_000, 1, u64::MAX), None);
        assert_eq!(khz_from_delta(5, 0, 1, u64::MAX), None);
        assert_eq!(
            khz_from_delta(100, 10_000, 100_000, 10_000_000),
            None,
            "too slow"
        );
        assert_eq!(
            khz_from_delta(u64::MAX, 10_000, 1, u64::MAX),
            None,
            "overflow refused"
        );
    }

    #[test]
    fn pit_reload_values() {
        assert_eq!(pit_count_for_ms(10), Some(11931));
        assert_eq!(pit_count_for_ms(0), None);
        assert_eq!(pit_count_for_ms(100), None, "does not fit 16 bits");
    }

    #[test]
    fn initial_count_checks() {
        // 62.5 MHz timer (62500 kHz), 1 ms tick
        assert_eq!(initial_count(62_500, 1_000), Ok(62_500));
        assert_eq!(initial_count(0, 1000), Err(SmpError::Unsupported));
        assert_eq!(initial_count(u64::MAX, 1000), Err(SmpError::Unsupported));
        assert_eq!(
            initial_count(500_000_000, 100_000_000),
            Err(SmpError::Unsupported),
            "exceeds 32 bits"
        );
    }

    #[test]
    fn tick_accounting_sets_resched_once_per_slice() {
        let c = cpu_local::current();
        c.sched_ticks.store(0, Ordering::SeqCst);
        c.need_resched.store(false, Ordering::SeqCst);
        let mut hits = 0;
        for _ in 0..SLICE_TICKS * 3 {
            if account_tick() {
                hits += 1;
            }
        }
        assert_eq!(hits, 3);
        assert_eq!(c.timer_ticks.load(Ordering::SeqCst), SLICE_TICKS * 3);
        assert!(c.need_resched.load(Ordering::SeqCst));
    }

    #[test]
    fn ticks_are_per_cpu() {
        let w = cpu_local::sim_world();
        cpu_local::sim_set_cpu(1);
        account_tick();
        account_tick();
        cpu_local::sim_set_cpu(2);
        account_tick();
        assert_eq!(w[1].timer_ticks.load(Ordering::SeqCst), 2);
        assert_eq!(w[2].timer_ticks.load(Ordering::SeqCst), 1);
        assert_eq!(w[0].timer_ticks.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn programming_uses_the_reserved_vector_and_periodic_mode() {
        let mut a = Lapic::new(FakeApic::new(Mode::XApic));
        program_periodic(&mut a, 1234).unwrap();
        let w = &a.acc_writes();
        assert!(w.contains(&(REG_TIMER_DIV, DIVIDE_BY_16)));
        assert!(w.contains(&(REG_LVT_TIMER, LVT_PERIODIC | 0xF8)));
        assert_eq!(
            w.last(),
            Some(&(REG_TIMER_INIT, 1234)),
            "count written last, starting the timer"
        );
        assert_eq!(program_periodic(&mut a, 0), Err(SmpError::Unsupported));
        stop_timer(&mut a);
        assert_eq!(a.acc_writes().last(), Some(&(REG_TIMER_INIT, 0)));
    }

    #[test]
    fn time_conversion_needs_calibration() {
        set_sim_calibration(0, 0);
        assert_eq!(tsc_to_us(1000), None);
        set_sim_calibration(2_000_000, 62_500);
        assert_eq!(tsc_to_us(2_000_000), Some(1000));
        assert_eq!(us_to_tsc(1000), Some(2_000_000));
        set_sim_calibration(0, 0);
    }
}
