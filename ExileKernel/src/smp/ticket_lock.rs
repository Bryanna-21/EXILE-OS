//! FIFO ticket lock for SMP (Mission C5). SPDX-License-Identifier: Apache-2.0
//!
//! Usage contract:
//! * `lock()` disables local interrupts *and* preemption for the lifetime of the guard, and the
//!   guard restores the previous interrupt state on drop. Therefore the lock may also be taken
//!   from interrupt handlers: a handler can never preempt a holder on the same CPU, so the
//!   classic "ISR spins on a lock its own CPU's thread holds" deadlock cannot occur.
//! * Not re-entrant. A same-CPU re-lock is detected and panics (a kernel bug) instead of
//!   spinning forever.
//! * Never hold the guard across a context switch or a blocking call; the guard is `!Send`.
//! * Strict FIFO: waiters are served in ticket order, so no CPU starves.
//! * Lock order: callers define it; this type has no ranking. Document nesting at each use.
use super::cpu_local;
use super::preempt;
use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

const NO_OWNER: u32 = u32::MAX;

pub struct TicketLock<T> {
    next: AtomicU32,
    serving: AtomicU32,
    owner: AtomicU32,
    contended: AtomicU64,
    value: UnsafeCell<T>,
}

// SAFETY: `value` is reachable only through a guard, and a guard exists only between acquiring
// a ticket that equals `serving` (Acquire) and the Release store that advances `serving`, so at
// most one CPU accesses it at a time and writes are published to the next holder.
unsafe impl<T: Send> Sync for TicketLock<T> {}
unsafe impl<T: Send> Send for TicketLock<T> {}

pub struct TicketGuard<'a, T> {
    lock: &'a TicketLock<T>,
    ticket: u32,
    irq_was_enabled: bool,
    _not_send: PhantomData<*mut ()>,
}

impl<T> TicketLock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            next: AtomicU32::new(0),
            serving: AtomicU32::new(0),
            owner: AtomicU32::new(NO_OWNER),
            contended: AtomicU64::new(0),
            value: UnsafeCell::new(value),
        }
    }

    /// Acquisitions that had to wait.
    pub fn contended(&self) -> u64 {
        self.contended.load(Ordering::Relaxed)
    }

    pub fn is_locked(&self) -> bool {
        self.next.load(Ordering::Acquire) != self.serving.load(Ordering::Acquire)
    }

    pub fn lock(&self) -> TicketGuard<'_, T> {
        let irq = preempt::irq_save();
        let me = cpu_local::current_id();
        assert!(
            self.owner.load(Ordering::Acquire) != me,
            "ticket lock: recursive acquisition on the same CPU"
        );
        preempt::disable().expect("ticket lock: preemption depth overflow");
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        if self.serving.load(Ordering::Acquire) != ticket {
            self.contended.fetch_add(1, Ordering::Relaxed);
            while self.serving.load(Ordering::Acquire) != ticket {
                core::hint::spin_loop();
            }
        }
        self.owner.store(me, Ordering::Release);
        TicketGuard {
            lock: self,
            ticket,
            irq_was_enabled: irq,
            _not_send: PhantomData,
        }
    }

    pub fn try_lock(&self) -> Option<TicketGuard<'_, T>> {
        let irq = preempt::irq_save();
        let serving = self.serving.load(Ordering::Acquire);
        // Taking ticket `serving` succeeds only if nobody holds or waits.
        if self
            .next
            .compare_exchange(
                serving,
                serving.wrapping_add(1),
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .is_err()
        {
            preempt::irq_restore(irq);
            return None;
        }
        if preempt::disable().is_err() {
            self.serving
                .store(serving.wrapping_add(1), Ordering::Release);
            preempt::irq_restore(irq);
            return None;
        }
        self.owner.store(cpu_local::current_id(), Ordering::Release);
        Some(TicketGuard {
            lock: self,
            ticket: serving,
            irq_was_enabled: irq,
            _not_send: PhantomData,
        })
    }
}

impl<T> Deref for TicketGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the guard proves exclusive ownership (see the Sync impl).
        unsafe { &*self.lock.value.get() }
    }
}
impl<T> DerefMut for TicketGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as above, and `&mut self` makes this the only reference through this guard.
        unsafe { &mut *self.lock.value.get() }
    }
}
impl<T> Drop for TicketGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.owner.store(NO_OWNER, Ordering::Release);
        self.lock
            .serving
            .store(self.ticket.wrapping_add(1), Ordering::Release);
        let _ = preempt::enable();
        preempt::irq_restore(self.irq_was_enabled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A machine whose slots carry their own ids (as `init_slot` does at boot).
    fn machine() -> &'static [cpu_local::CpuLocal; super::super::MAX_CPUS] {
        let w = cpu_local::sim_world();
        for i in 0..5u32 {
            cpu_local::init_slot(i, i, 0x1000 * (i as u64 + 1)).unwrap();
        }
        w
    }

    #[test]
    fn basic_exclusion_and_state_restore() {
        let l = TicketLock::new(5u32);
        assert!(preempt::irqs_enabled());
        {
            let mut g = l.lock();
            *g += 1;
            assert!(!preempt::irqs_enabled(), "interrupts are off while held");
            assert_eq!(preempt::count(), 1);
            assert!(l.try_lock().is_none());
            assert!(!preempt::can_schedule());
        }
        assert!(preempt::irqs_enabled());
        assert_eq!(preempt::count(), 0);
        assert_eq!(*l.lock(), 6);
    }

    #[test]
    fn irq_state_is_restored_not_forced_on() {
        let l = TicketLock::new(0u8);
        let was = preempt::irq_save();
        drop(l.lock());
        assert!(
            !preempt::irqs_enabled(),
            "was disabled before, stays disabled"
        );
        preempt::irq_restore(was);
        assert!(preempt::irqs_enabled());
    }

    #[test]
    fn try_lock_failure_leaves_no_residue() {
        let l = TicketLock::new(());
        let g = l.lock();
        for _ in 0..10 {
            assert!(l.try_lock().is_none());
        }
        drop(g);
        assert!(!l.is_locked());
        drop(l.try_lock().unwrap());
        assert_eq!(preempt::count(), 0);
        assert!(preempt::irqs_enabled());
    }

    #[test]
    #[should_panic(expected = "recursive")]
    fn same_cpu_recursion_is_detected() {
        let l = TicketLock::new(());
        let _a = l.lock();
        let _b = l.lock();
    }

    #[test]
    fn real_concurrency_counter_is_exact() {
        struct Shared(UnsafeCell<u64>);
        unsafe impl Sync for Shared {}
        let world = machine();
        // Reserve a distinct simulated CPU for the test coordinator so it can hold the lock
        // while all four workers take tickets and enter the contended path.
        cpu_local::sim_adopt(world, 4);
        let lock = Arc::new(TicketLock::new(Shared(UnsafeCell::new(0))));
        let held = lock.lock();
        let mut hs = vec![];
        for cpu in 0..4u32 {
            let lock = lock.clone();
            hs.push(std::thread::spawn(move || {
                cpu_local::sim_adopt(world, cpu);
                for _ in 0..20_000 {
                    let g = lock.lock();
                    // Deliberately non-atomic read-modify-write: only the lock protects it.
                    unsafe {
                        let p = g.0.get();
                        let v = p.read_volatile();
                        p.write_volatile(v + 1);
                    }
                }
                assert_eq!(preempt::count(), 0);
            }));
        }
        // The held guard prevents any worker from completing an acquisition before each one
        // has incremented the contention counter. This makes the contention assertion deterministic.
        for _ in 0..100_000 {
            if lock.contended() >= 4 {
                break;
            }
            std::thread::yield_now();
        }
        assert!(
            lock.contended() >= 4,
            "all four workers must reach the contended path"
        );
        drop(held);
        for h in hs {
            h.join().unwrap();
        }
        let g = lock.lock();
        assert_eq!(unsafe { *g.0.get() }, 80_000);
        assert!(
            lock.contended() >= 4,
            "all four workers must have contended"
        );
    }

    #[test]
    fn fifo_ordering() {
        let world = machine();
        let lock = Arc::new(TicketLock::new(Vec::<u32>::new()));
        let first = lock.lock();
        let mut hs = vec![];
        for cpu in 1..4u32 {
            let l2 = lock.clone();
            hs.push(std::thread::spawn(move || {
                cpu_local::sim_adopt(world, cpu);
                l2.lock().push(cpu);
            }));
            // Let this waiter take its ticket before launching the next.
            while lock.next.load(Ordering::SeqCst) != cpu + 1 {
                std::thread::yield_now();
            }
        }
        drop(first);
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(*lock.lock(), vec![1, 2, 3]);
    }

    #[test]
    fn ticket_counter_wraparound() {
        let l = TicketLock::new(1u8);
        l.next.store(u32::MAX - 1, Ordering::SeqCst);
        l.serving.store(u32::MAX - 1, Ordering::SeqCst);
        for _ in 0..5 {
            let mut g = l.lock();
            *g += 1;
        }
        assert_eq!(*l.lock(), 6);
        assert!(!l.is_locked());
    }
}
