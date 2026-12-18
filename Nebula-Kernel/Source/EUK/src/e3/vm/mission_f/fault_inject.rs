//! Deterministic fault-injection wrappers around the three VM dependency traits.
//!
//! These are real (non-`cfg(test)`) types so the same failure scenarios can run on
//! the host over a host heap window and, in the opt-in kernel self-test, over the
//! real frame allocator and the real mapped-window backend. A wrapper with nothing
//! armed forwards every call unchanged; an armed wrapper fails the selected calls
//! *before* touching the wrapped object, so the wrapped object's state is exactly
//! what a genuine refusal would have left behind.
use super::super::{
    backend::{BackendError, PageTableMemory},
    frame_source::{FrameLease, FrameSource, FrameSourceError},
    tlb::{TlbError, TlbInvalidator},
};
use core::cell::Cell;

/// Skip `skip` events, then fail the next `count`. `Cell` lets `&self` methods
/// (`FrameSource::validate`, `PageTableMemory::read_entry`) consume it.
#[derive(Debug, Clone)]
pub struct Countdown {
    skip: Cell<usize>,
    count: Cell<usize>,
    /// Every event ever offered to `fire`, armed or not. A dry run of a workload
    /// reads this to learn how many distinct injection points each channel has.
    seen: Cell<usize>,
    /// While paused, `fire` is inert: it neither fails nor counts. Checkers pause a
    /// channel so that *observing* the system does not consume or trip an injection.
    paused: Cell<bool>,
}

impl Countdown {
    pub const fn disarmed() -> Self {
        Self {
            skip: Cell::new(0),
            count: Cell::new(0),
            seen: Cell::new(0),
            paused: Cell::new(false),
        }
    }
    pub fn pause(&self) {
        self.paused.set(true);
    }
    pub fn resume(&self) {
        self.paused.set(false);
    }
    /// Events offered since construction or the last `reset_seen`.
    pub fn seen(&self) -> usize {
        self.seen.get()
    }
    pub fn reset_seen(&self) {
        self.seen.set(0);
    }
    pub fn arm(&self, skip: usize, count: usize) {
        self.skip.set(skip);
        self.count.set(count);
    }
    pub fn disarm(&self) {
        self.arm(0, 0);
    }
    pub fn is_armed(&self) -> bool {
        self.count.get() != 0
    }
    /// True when this event must fail.
    pub fn fire(&self) -> bool {
        if self.paused.get() {
            return false;
        }
        self.seen.set(self.seen.get() + 1);
        if self.count.get() == 0 {
            false
        } else if self.skip.get() > 0 {
            self.skip.set(self.skip.get() - 1);
            false
        } else {
            self.count.set(self.count.get() - 1);
            true
        }
    }
}

/// Failure-injecting `FrameSource`.
pub struct InjectFrames<F> {
    inner: F,
    pub fail_allocate: Countdown,
    /// Make `validate` report an invalid lease without touching ownership.
    pub reject_validate: Countdown,
    pub fail_release: Countdown,
}

impl<F> InjectFrames<F> {
    pub const fn new(inner: F) -> Self {
        Self {
            inner,
            fail_allocate: Countdown::disarmed(),
            reject_validate: Countdown::disarmed(),
            fail_release: Countdown::disarmed(),
        }
    }
    pub fn inner(&self) -> &F {
        &self.inner
    }
}

impl<F: FrameSource> FrameSource for InjectFrames<F> {
    fn allocate(&mut self) -> Result<FrameLease, FrameSourceError> {
        if self.fail_allocate.fire() {
            return Err(FrameSourceError::InjectedFailure);
        }
        self.inner.allocate()
    }
    fn validate(&self, lease: FrameLease) -> bool {
        if self.reject_validate.fire() {
            return false;
        }
        self.inner.validate(lease)
    }
    fn release(&mut self, lease: FrameLease) -> Result<(), FrameSourceError> {
        if self.fail_release.fire() {
            // The wrapped source is not consulted: the lease stays owned.
            return Err(FrameSourceError::InjectedFailure);
        }
        self.inner.release(lease)
    }
}

/// Failure-injecting `PageTableMemory`.
pub struct InjectBackend<B> {
    inner: B,
    pub fail_register: Countdown,
    pub fail_write: Countdown,
    pub fail_unregister: Countdown,
}

impl<B> InjectBackend<B> {
    pub const fn new(inner: B) -> Self {
        Self {
            inner,
            fail_register: Countdown::disarmed(),
            fail_write: Countdown::disarmed(),
            fail_unregister: Countdown::disarmed(),
        }
    }
    pub fn inner(&self) -> &B {
        &self.inner
    }
}

impl<B: PageTableMemory> PageTableMemory for InjectBackend<B> {
    fn zero_table(&mut self, physical: u64) -> Result<(), BackendError> {
        self.inner.zero_table(physical)
    }
    fn zero_table_owned(&mut self, physical: u64, lease: FrameLease) -> Result<(), BackendError> {
        if self.fail_register.fire() {
            return Err(BackendError::InjectedFailure);
        }
        self.inner.zero_table_owned(physical, lease)
    }
    fn read_entry(&self, table: u64, index: usize) -> Result<u64, BackendError> {
        self.inner.read_entry(table, index)
    }
    fn write_entry(&mut self, table: u64, index: usize, value: u64) -> Result<(), BackendError> {
        if self.fail_write.fire() {
            return Err(BackendError::InjectedFailure);
        }
        self.inner.write_entry(table, index, value)
    }
    fn release_table(&mut self, physical: u64) {
        self.inner.release_table(physical)
    }
    fn release_table_checked(&mut self, physical: u64) -> Result<(), BackendError> {
        if self.fail_unregister.fire() {
            return Err(BackendError::InjectedFailure);
        }
        self.inner.release_table_checked(physical)
    }
}

/// Failure-injecting `TlbInvalidator`.
pub struct InjectTlb<T> {
    inner: T,
    pub fail: Countdown,
}

impl<T> InjectTlb<T> {
    pub const fn new(inner: T) -> Self {
        Self {
            inner,
            fail: Countdown::disarmed(),
        }
    }
    pub fn inner(&self) -> &T {
        &self.inner
    }
    pub fn inner_mut(&mut self) -> &mut T {
        &mut self.inner
    }
}

impl<T: TlbInvalidator> TlbInvalidator for InjectTlb<T> {
    fn invalidate_page(&mut self, virtual_address: u64) -> Result<(), TlbError> {
        if self.fail.fire() {
            return Err(TlbError::InjectedFailure);
        }
        self.inner.invalidate_page(virtual_address)
    }
    fn invalidate_all(&mut self) -> Result<(), TlbError> {
        if self.fail.fire() {
            return Err(TlbError::InjectedFailure);
        }
        self.inner.invalidate_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e3::vm::{backend::MockBackend, frame_source::MockFrames, tlb::MockTlb};

    #[test]
    fn countdown_skips_then_fails_exactly_count_times() {
        let c = Countdown::disarmed();
        assert!(!c.fire());
        c.arm(2, 2);
        let seq: [bool; 6] = core::array::from_fn(|_| c.fire());
        assert_eq!(seq, [false, false, true, true, false, false]);
        assert!(!c.is_armed());
        assert_eq!(c.seen(), 7, "every offered event is counted, armed or not");
        c.reset_seen();
        assert_eq!(c.seen(), 0);
        c.arm(0, 1);
        c.pause();
        assert!(!c.fire(), "a paused channel never fails");
        assert_eq!(c.seen(), 0, "and does not count");
        c.resume();
        assert!(c.fire(), "the armed failure was preserved across the pause");
    }

    #[test]
    fn frames_wrapper_forwards_and_injects_without_touching_inner_state() {
        let mut f = InjectFrames::new(MockFrames::<4>::new(0x1000));
        let a = f.allocate().unwrap();
        assert!(f.validate(a));
        f.reject_validate.arm(0, 1);
        assert!(!f.validate(a), "injected rejection");
        assert!(f.validate(a), "ownership itself was never changed");
        f.fail_release.arm(0, 1);
        assert_eq!(f.release(a), Err(FrameSourceError::InjectedFailure));
        assert_eq!(
            f.inner().live(),
            1,
            "lease still owned after failed release"
        );
        f.release(a).unwrap();
        assert_eq!(f.inner().live(), 0);
        f.fail_allocate.arm(0, 1);
        assert_eq!(f.allocate(), Err(FrameSourceError::InjectedFailure));
        assert!(f.allocate().is_ok());
    }

    #[test]
    fn backend_wrapper_fails_before_the_write_reaches_the_table() {
        let mut f = MockFrames::<2>::new(0x1000);
        let l = f.allocate().unwrap();
        let mut b = InjectBackend::new(MockBackend::<2>::new());
        b.fail_register.arm(0, 1);
        assert_eq!(
            b.zero_table_owned(l.physical(), l),
            Err(BackendError::InjectedFailure)
        );
        assert_eq!(b.inner().table_count(), 0);
        b.zero_table_owned(l.physical(), l).unwrap();
        b.fail_write.arm(0, 1);
        assert_eq!(
            b.write_entry(l.physical(), 3, 7),
            Err(BackendError::InjectedFailure)
        );
        assert_eq!(b.read_entry(l.physical(), 3), Ok(0), "entry unchanged");
        b.write_entry(l.physical(), 3, 7).unwrap();
        b.fail_unregister.arm(0, 1);
        assert_eq!(
            b.release_table_checked(l.physical()),
            Err(BackendError::InjectedFailure)
        );
        assert_eq!(b.inner().table_count(), 1, "registration intact");
        b.release_table_checked(l.physical()).unwrap();
    }

    #[test]
    fn tlb_wrapper_counts_page_and_full_flushes() {
        let mut t = InjectTlb::new(MockTlb::new());
        t.fail.arm(1, 1);
        t.invalidate_page(0x4000).unwrap();
        assert_eq!(t.invalidate_all(), Err(TlbError::InjectedFailure));
        t.invalidate_all().unwrap();
        assert_eq!(t.inner().len, 2);
    }
}
