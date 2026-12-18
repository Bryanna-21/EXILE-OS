//! Preemption and interrupt-context accounting (Mission C5). SPDX-License-Identifier: Apache-2.0
//!
//! Per-CPU counters live in [`CpuLocal`](super::cpu_local::CpuLocal):
//! * `preempt_count`: nesting depth of `disable()`; non-zero means "do not schedule here".
//! * `irq_depth`: nesting depth of hardware interrupt handlers; non-zero means interrupt context.
//! * `need_resched`: set by the timer tick or a reschedule IPI; consumed by `schedule()` callers.
//!
//! Rules enforced by [`can_schedule`]: never schedule with preemption disabled, in interrupt
//! context, or with interrupts off. The interrupt entry path (`irq_enter`/`irq_exit`, called
//! from `ipi::dispatch` and the timer handler) maintains `irq_depth`.
//!
//! Preemption points: the kernel does not switch threads on `iretq` from an arbitrary
//! interrupted instruction. A thread is preempted at `enable()` (when the count returns to zero
//! with `need_resched` set) or at an explicit `point()`. That is a documented limitation.
use super::cpu_local::{self, CpuLocal};
use core::sync::atomic::Ordering;

// --- interrupt flag primitives -----------------------------------------------------------

#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn irqs_enabled() -> bool {
    let flags: u64;
    // SAFETY: pushfq/pop only reads RFLAGS; uses the stack so `nostack` is not claimed.
    unsafe { core::arch::asm!("pushfq", "pop {}", out(reg) flags, options(preserves_flags)) };
    flags & 0x200 != 0
}

/// Disables local interrupts and returns whether they were enabled.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn irq_save() -> bool {
    let was = irqs_enabled();
    // SAFETY: `cli` has no memory effects; ring 0 only.
    unsafe { core::arch::asm!("cli", options(nomem, nostack)) };
    was
}

/// Re-enables local interrupts only if `was_enabled`.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn irq_restore(was_enabled: bool) {
    if was_enabled {
        // SAFETY: restores the state `irq_save` observed.
        unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
    }
}

#[cfg(test)]
std::thread_local! {
    static SIM_IF: core::cell::Cell<bool> = const { core::cell::Cell::new(true) };
}
#[cfg(test)]
pub fn irqs_enabled() -> bool {
    SIM_IF.with(|c| c.get())
}
#[cfg(test)]
pub fn irq_save() -> bool {
    SIM_IF.with(|c| c.replace(false))
}
#[cfg(test)]
pub fn irq_restore(was: bool) {
    if was {
        SIM_IF.with(|c| c.set(true));
    }
}

#[cfg(all(not(test), not(target_arch = "x86_64")))]
pub fn irqs_enabled() -> bool {
    false
}
#[cfg(all(not(test), not(target_arch = "x86_64")))]
pub fn irq_save() -> bool {
    false
}
#[cfg(all(not(test), not(target_arch = "x86_64")))]
pub fn irq_restore(_was: bool) {}

// --- preemption ----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreemptError {
    /// `enable()` without a matching `disable()`.
    Underflow,
    /// Nesting deeper than the counter allows.
    Overflow,
}

pub const MAX_PREEMPT_DEPTH: u32 = 0xFFFF;

pub fn disable() -> Result<(), PreemptError> {
    let c = cpu_local::current();
    let mut count = c.preempt_count.load(Ordering::Acquire);
    loop {
        if count >= MAX_PREEMPT_DEPTH {
            return Err(PreemptError::Overflow);
        }
        match c.preempt_count.compare_exchange(
            count,
            count + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return Ok(()),
            Err(actual) => count = actual,
        }
    }
}

/// Decrements the count. Returns `Ok(true)` when the count reached zero *and* a reschedule is
/// pending and allowed, meaning the caller should call the scheduler now.
pub fn enable() -> Result<bool, PreemptError> {
    let c = cpu_local::current();
    let mut before = c.preempt_count.load(Ordering::Acquire);
    loop {
        if before == 0 {
            return Err(PreemptError::Underflow);
        }
        match c.preempt_count.compare_exchange(
            before,
            before - 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                return Ok(before == 1
                    && c.need_resched.load(Ordering::Acquire)
                    && can_schedule_on(c));
            }
            Err(actual) => before = actual,
        }
    }
}

pub fn count() -> u32 {
    cpu_local::current().preempt_count.load(Ordering::Acquire)
}

pub fn irq_depth() -> u32 {
    cpu_local::current().irq_depth.load(Ordering::Acquire)
}

pub fn in_interrupt() -> bool {
    irq_depth() != 0
}

/// Interrupt entry bookkeeping. Interrupt handlers run with the gate having cleared IF, so the
/// per-CPU counters need no further protection.
pub fn irq_enter() {
    let c = cpu_local::current();
    c.irq_depth.fetch_add(1, Ordering::AcqRel);
}

pub fn irq_exit() {
    let c = cpu_local::current();
    // Saturating: an unbalanced exit is a bug, but must not wrap to u32::MAX and wedge the CPU
    // in "interrupt context" forever.
    let mut depth = c.irq_depth.load(Ordering::Acquire);
    while depth != 0 {
        match c.irq_depth.compare_exchange(
            depth,
            depth - 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(actual) => depth = actual,
        }
    }
}

fn can_schedule_on(c: &CpuLocal) -> bool {
    c.preempt_count.load(Ordering::Acquire) == 0
        && c.irq_depth.load(Ordering::Acquire) == 0
        && irqs_enabled()
}

/// True only when a context switch may happen on this CPU right now.
pub fn can_schedule() -> bool {
    can_schedule_on(cpu_local::current())
}

pub fn set_need_resched() {
    cpu_local::current().need_resched.store(true, Ordering::Release);
}

/// Consumes the pending flag; returns true if a reschedule was requested.
pub fn take_need_resched() -> bool {
    cpu_local::current().need_resched.swap(false, Ordering::AcqRel)
}

/// Explicit preemption point: true if the caller should schedule (flag consumed).
pub fn point() -> bool {
    can_schedule() && take_need_resched()
}

/// RAII preemption-disable guard.
pub struct PreemptGuard(());
impl PreemptGuard {
    pub fn new() -> Result<Self, PreemptError> {
        disable()?;
        Ok(Self(()))
    }
}
impl Drop for PreemptGuard {
    fn drop(&mut self) {
        let _ = enable();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh(id: u32) {
        cpu_local::sim_set_cpu(id);
        let c = cpu_local::current();
        c.preempt_count.store(0, Ordering::SeqCst);
        c.irq_depth.store(0, Ordering::SeqCst);
        c.need_resched.store(false, Ordering::SeqCst);
        irq_restore(true);
    }

    #[test]
    fn nesting_and_underflow() {
        fresh(0);
        assert_eq!(enable(), Err(PreemptError::Underflow));
        disable().unwrap();
        disable().unwrap();
        assert_eq!(count(), 2);
        assert_eq!(enable(), Ok(false));
        assert_eq!(enable(), Ok(false));
        assert_eq!(count(), 0);
    }

    #[test]
    fn enable_reports_pending_reschedule_only_at_zero() {
        fresh(1);
        disable().unwrap();
        disable().unwrap();
        set_need_resched();
        assert_eq!(enable(), Ok(false), "still nested");
        assert_eq!(enable(), Ok(true), "reached zero with a pending resched");
        assert!(take_need_resched());
        assert!(!take_need_resched());
    }

    #[test]
    fn never_schedule_in_interrupt_or_with_irqs_off_or_disabled() {
        fresh(2);
        assert!(can_schedule());
        irq_enter();
        assert!(in_interrupt());
        assert!(!can_schedule());
        irq_exit();
        assert!(can_schedule());
        let was = irq_save();
        assert!(!can_schedule());
        irq_restore(was);
        let g = PreemptGuard::new().unwrap();
        assert!(!can_schedule());
        drop(g);
        assert!(can_schedule());
    }

    #[test]
    fn irq_exit_does_not_wrap() {
        fresh(3);
        irq_exit();
        assert_eq!(irq_depth(), 0);
        set_need_resched();
        irq_enter();
        assert!(!point(), "interrupt context must not schedule");
        irq_exit();
        assert!(point());
    }

    #[test]
    fn counters_are_per_cpu() {
        fresh(0);
        fresh(1);
        disable().unwrap();
        cpu_local::sim_set_cpu(0);
        assert_eq!(count(), 0);
        cpu_local::sim_set_cpu(1);
        assert_eq!(count(), 1);
        enable().unwrap();
    }

    #[test]
    fn depth_limit_is_an_error_not_a_wrap() {
        fresh(4);
        cpu_local::current()
            .preempt_count
            .store(MAX_PREEMPT_DEPTH, Ordering::SeqCst);
        assert_eq!(disable(), Err(PreemptError::Overflow));
        cpu_local::current().preempt_count.store(0, Ordering::SeqCst);
    }
}
