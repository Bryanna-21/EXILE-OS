//! Invalidation requests, batching, and a generation-tracking TLB wrapper (F4).
//!
//! `TrackedTlb` wraps whatever `TlbInvalidator` the VM already uses (the F3 inactive
//! root recorder, a mock, or later a real one). It adds no instruction of its own: it
//! forwards each invalidation, and on success records the page in a bounded batch of
//! "what remote CPUs would have to invalidate" and advances the TLB generation.
//!
//! SMP: the default constructor has no remote hook and leaves remote invalidations
//! visibly pending. An opt-in synchronous callback can use the existing C5 IPI
//! shootdown path; generation bits are acknowledged only after that callback succeeds.
use super::{
    generation::Epoch,
    tlb_generation::{TlbGenError, TlbGeneration},
};
use crate::e3::vm::{
    geometry::PAGE_SIZE,
    tlb::{TlbError, TlbInvalidator},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidationRequest {
    Page(u64),
    Range { start: u64, pages: u64 },
    Full,
}

/// A bounded set of pending page invalidations. When it would overflow it degrades to
/// a full flush, which is always a superset, so no page is ever lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidationBatch<const N: usize> {
    pages: [u64; N],
    len: usize,
    full: bool,
}

impl<const N: usize> InvalidationBatch<N> {
    pub const fn new() -> Self {
        Self {
            pages: [0; N],
            len: 0,
            full: false,
        }
    }
    pub const fn is_full_flush(&self) -> bool {
        self.full
    }
    pub const fn len(&self) -> usize {
        self.len
    }
    pub const fn is_empty(&self) -> bool {
        self.len == 0 && !self.full
    }
    pub fn pages(&self) -> &[u64] {
        &self.pages[..self.len]
    }
    pub fn covers(&self, address: u64) -> bool {
        self.full || self.pages().contains(&(address & !(PAGE_SIZE - 1)))
    }

    pub fn push(&mut self, request: InvalidationRequest) {
        if self.full {
            return;
        }
        match request {
            InvalidationRequest::Full => self.set_full(),
            InvalidationRequest::Page(va) => self.add_page(va & !(PAGE_SIZE - 1)),
            InvalidationRequest::Range { start, pages } => {
                let base = start & !(PAGE_SIZE - 1);
                if pages as u128 > (N - self.len) as u128 {
                    self.set_full();
                    return;
                }
                for i in 0..pages {
                    match i.checked_mul(PAGE_SIZE).and_then(|o| base.checked_add(o)) {
                        Some(va) => self.add_page(va),
                        None => {
                            self.set_full();
                            return;
                        }
                    }
                }
            }
        }
    }

    fn add_page(&mut self, va: u64) {
        if self.pages().contains(&va) {
            return;
        }
        if self.len == N {
            self.set_full();
            return;
        }
        self.pages[self.len] = va;
        self.len += 1;
    }

    fn set_full(&mut self) {
        self.full = true;
        self.len = 0;
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// Applies the batch to `tlb` in ascending page order. On a failure the pages
    /// already invalidated are dropped and the rest are kept, so a retry resumes.
    /// Returns how many invalidation operations succeeded.
    pub fn drain_into<T: TlbInvalidator>(&mut self, tlb: &mut T) -> Result<usize, TlbError> {
        if self.full {
            tlb.invalidate_all()?;
            self.clear();
            return Ok(1);
        }
        self.pages[..self.len].sort_unstable();
        let mut done = 0;
        while done < self.len {
            if let Err(e) = tlb.invalidate_page(self.pages[done]) {
                self.pages.copy_within(done..self.len, 0);
                self.len -= done;
                return Err(e);
            }
            done += 1;
        }
        self.clear();
        Ok(done)
    }
}

impl<const N: usize> Default for InvalidationBatch<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShootdownError {
    /// No cross-CPU invalidation mechanism exists.
    Unsupported,
    Failed,
}

/// Manual/asynchronous SMP request interface. Implementations must deliver `batch`
/// to every CPU in `cpus`; the caller records completion separately through
/// `TlbGeneration::acknowledge_remote`. For synchronous completion, use
/// `ShootdownCallback` instead.
pub trait ShootdownHook {
    fn request(
        &mut self,
        cpus: u8,
        epoch: Epoch,
        batch: &InvalidationBatch<REMOTE_BATCH>,
    ) -> Result<(), ShootdownError>;
}

/// Default hook when no real remote invalidation mechanism is supplied; it refuses.
pub struct NoSmp;

impl ShootdownHook for NoSmp {
    fn request(
        &mut self,
        _: u8,
        _: Epoch,
        _: &InvalidationBatch<REMOTE_BATCH>,
    ) -> Result<(), ShootdownError> {
        Err(ShootdownError::Unsupported)
    }
}

/// Pages remembered for remote CPUs before degrading to "flush everything".
pub const REMOTE_BATCH: usize = 16;

/// Synchronous shootdown callback. Success means every CPU in the mask flushed and
/// acknowledged the supplied batch; failure leaves all remote bits pending.
pub type ShootdownCallback =
    fn(u8, Epoch, &InvalidationBatch<REMOTE_BATCH>) -> Result<(), ShootdownError>;

pub struct TrackedTlb<T: TlbInvalidator> {
    inner: T,
    generation: TlbGeneration,
    cpu: u8,
    remote: InvalidationBatch<REMOTE_BATCH>,
    shootdown: Option<ShootdownCallback>,
}

impl<T: TlbInvalidator> TrackedTlb<T> {
    pub const fn new(inner: T, local_cpu: u8) -> Self {
        Self {
            inner,
            generation: TlbGeneration::new(),
            cpu: local_cpu,
            remote: InvalidationBatch::new(),
            shootdown: None,
        }
    }

    pub const fn new_with_callback(
        inner: T,
        local_cpu: u8,
        shootdown: ShootdownCallback,
    ) -> Self {
        Self {
            inner,
            generation: TlbGeneration::new(),
            cpu: local_cpu,
            remote: InvalidationBatch::new(),
            shootdown: Some(shootdown),
        }
    }

    pub const fn generation(&self) -> &TlbGeneration {
        &self.generation
    }
    pub fn generation_mut(&mut self) -> &mut TlbGeneration {
        &mut self.generation
    }
    pub const fn local_cpu(&self) -> u8 {
        self.cpu
    }
    pub fn inner(&self) -> &T {
        &self.inner
    }
    pub fn inner_mut(&mut self) -> &mut T {
        &mut self.inner
    }
    pub const fn remote_batch(&self) -> &InvalidationBatch<REMOTE_BATCH> {
        &self.remote
    }

    fn tracked(&mut self, request: InvalidationRequest) -> Result<(), TlbError> {
        let epoch = self
            .generation
            .begin_change(self.cpu)
            .map_err(|_| TlbError::HardwareFault)?;
        let result = match request {
            InvalidationRequest::Page(va) => self.inner.invalidate_page(va),
            _ => self.inner.invalidate_all(),
        };
        // The epoch is advanced even when the local invalidation failed (fail safe:
        // it can only cause extra flushes). The batch and local sync are only updated
        // on success.
        result?;
        self.remote.push(request);
        self.generation
            .complete_local(self.cpu, epoch)
            .map_err(|_| TlbError::HardwareFault)?;

        if let Some(shootdown) = self.shootdown {
            let cpus = self.generation.remote_pending();
            if cpus != 0 {
                shootdown(cpus, epoch, &self.remote).map_err(|_| TlbError::HardwareFault)?;
                let mut pending = cpus;
                while pending != 0 {
                    let cpu = pending.trailing_zeros() as u8;
                    self.acknowledge_remote(cpu)
                        .map_err(|_| TlbError::HardwareFault)?;
                    pending &= pending - 1;
                }
            }
        }
        Ok(())
    }

    /// Hands the pending remote work to `hook`. The pending bits are NOT cleared:
    /// only an acknowledgement does that.
    pub fn request_remote<H: ShootdownHook>(
        &mut self,
        hook: &mut H,
    ) -> Result<bool, ShootdownError> {
        let cpus = self.generation.remote_pending();
        if cpus == 0 {
            return Ok(false);
        }
        hook.request(cpus, self.generation.epoch(), &self.remote)?;
        Ok(true)
    }

    /// Records a remote CPU's acknowledgement and clears the batch once nobody owes
    /// an invalidation any more.
    pub fn acknowledge_remote(&mut self, cpu: u8) -> Result<(), TlbGenError> {
        self.generation.acknowledge_remote(cpu)?;
        if self.generation.remote_pending() == 0 {
            self.remote.clear();
        }
        Ok(())
    }
}

impl<T: TlbInvalidator> TlbInvalidator for TrackedTlb<T> {
    fn invalidate_page(&mut self, virtual_address: u64) -> Result<(), TlbError> {
        self.tracked(InvalidationRequest::Page(virtual_address))
    }
    fn invalidate_all(&mut self) -> Result<(), TlbError> {
        self.tracked(InvalidationRequest::Full)
    }
}

/// Hardware C5 shootdown adapter. It returns success only after the IPI subsystem
/// reports acknowledgements from every online CPU in the requested active mask.
#[cfg(all(target_arch = "x86_64", not(test), euk_smp))]
pub fn c5_shootdown_callback(
    cpus: u8,
    _epoch: Epoch,
    batch: &InvalidationBatch<REMOTE_BATCH>,
) -> Result<(), ShootdownError> {
    use crate::smp::shootdown::{shootdown, Request};

    let targets = cpus as u64;
    if batch.is_full_flush() || batch.is_empty() {
        shootdown(Request::All, targets).map_err(|_| ShootdownError::Failed)?;
    } else {
        for &page in batch.pages() {
            shootdown(Request::Page(page), targets).map_err(|_| ShootdownError::Failed)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;

    /// A host TLB that records everything and can be told to fail.
    #[derive(Default)]
    pub struct RecordingTlb {
        pub pages: std::vec::Vec<u64>,
        pub full: usize,
        pub fail_after: Option<usize>,
        /// Fail exactly the call with this zero-based index, once.
        pub fail_once_at: Option<usize>,
        pub calls: usize,
    }
    impl RecordingTlb {
        fn gate(&mut self) -> Result<(), TlbError> {
            let index = self.calls;
            self.calls += 1;
            if self.fail_once_at == Some(index) {
                self.fail_once_at = None;
                return Err(TlbError::InjectedFailure);
            }
            match self.fail_after {
                Some(0) => Err(TlbError::InjectedFailure),
                Some(n) => {
                    self.fail_after = Some(n - 1);
                    Ok(())
                }
                None => Ok(()),
            }
        }
    }
    impl TlbInvalidator for RecordingTlb {
        fn invalidate_page(&mut self, v: u64) -> Result<(), TlbError> {
            self.gate()?;
            self.pages.push(v);
            Ok(())
        }
        fn invalidate_all(&mut self) -> Result<(), TlbError> {
            self.gate()?;
            self.full += 1;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::test_support::RecordingTlb;
    use super::*;

    #[test]
    fn batch_dedupes_normalizes_and_overflows_to_full() {
        let mut b = InvalidationBatch::<3>::new();
        b.push(InvalidationRequest::Page(0x4abc));
        b.push(InvalidationRequest::Page(0x4000));
        b.push(InvalidationRequest::Range {
            start: 0x5000,
            pages: 2,
        });
        assert_eq!((b.len(), b.pages()), (3, &[0x4000, 0x5000, 0x6000][..]));
        assert!(b.covers(0x6fff) && !b.covers(0x7000));
        b.push(InvalidationRequest::Page(0x9000));
        assert!(b.is_full_flush() && b.covers(0x1234_5000));
        let mut r = InvalidationBatch::<4>::new();
        r.push(InvalidationRequest::Range {
            start: 0x1000,
            pages: 5,
        });
        assert!(
            r.is_full_flush(),
            "a range larger than the batch is a full flush"
        );
        let mut o = InvalidationBatch::<4>::new();
        o.push(InvalidationRequest::Range {
            start: u64::MAX & !0xfff,
            pages: 2,
        });
        assert!(o.is_full_flush(), "address wrap degrades, never wraps");
    }

    #[test]
    fn drain_orders_ascending_and_resumes_after_failure() {
        let mut b = InvalidationBatch::<4>::new();
        for p in [0x9000, 0x3000, 0x6000] {
            b.push(InvalidationRequest::Page(p));
        }
        let mut t = RecordingTlb {
            fail_after: Some(1),
            ..Default::default()
        };
        assert_eq!(b.drain_into(&mut t), Err(TlbError::InjectedFailure));
        assert_eq!(t.pages, [0x3000]);
        assert_eq!(
            b.pages(),
            &[0x6000, 0x9000],
            "the failed page and later ones are kept"
        );
        t.fail_after = None;
        assert_eq!(b.drain_into(&mut t), Ok(2));
        assert_eq!(t.pages, [0x3000, 0x6000, 0x9000]);
        assert!(b.is_empty());
        b.push(InvalidationRequest::Full);
        assert_eq!(b.drain_into(&mut t), Ok(1));
        assert_eq!(t.full, 1);
    }

    #[test]
    fn tracked_tlb_advances_epoch_always_but_syncs_only_on_success() {
        let mut t = TrackedTlb::new(RecordingTlb::default(), 0);
        t.generation_mut().activate(0).unwrap();
        t.invalidate_page(0x4000).unwrap();
        assert_eq!(t.generation().epoch().get(), 1);
        assert!(t.generation().is_synced(0).unwrap());
        t.inner_mut().fail_after = Some(0);
        assert_eq!(t.invalidate_page(0x5000), Err(TlbError::InjectedFailure));
        assert_eq!(
            t.generation().epoch().get(),
            2,
            "epoch advanced (fail safe)"
        );
        assert!(
            !t.generation().is_synced(0).unwrap(),
            "failed flush must not look synced"
        );
        assert_eq!(
            t.remote_batch().pages(),
            &[0x4000],
            "failed page was not recorded"
        );
    }

    fn acknowledge_all(
        cpus: u8,
        _epoch: Epoch,
        batch: &InvalidationBatch<REMOTE_BATCH>,
    ) -> Result<(), ShootdownError> {
        assert_eq!(cpus, 0b100);
        assert_eq!(batch.pages(), &[0x6000]);
        Ok(())
    }

    fn fail_shootdown(
        _cpus: u8,
        _epoch: Epoch,
        _batch: &InvalidationBatch<REMOTE_BATCH>,
    ) -> Result<(), ShootdownError> {
        Err(ShootdownError::Failed)
    }

    #[test]
    fn synchronous_shootdown_acknowledges_only_after_hook_success() {
        let mut tracked =
            TrackedTlb::new_with_callback(RecordingTlb::default(), 0, acknowledge_all);
        tracked.generation_mut().activate(0).unwrap();
        tracked.generation_mut().activate(2).unwrap();
        tracked.invalidate_page(0x6000).unwrap();
        assert_eq!(tracked.generation().remote_pending(), 0);
        assert!(tracked.remote_batch().is_empty());
        assert!(tracked.generation().is_synced(0).unwrap());
    }

    #[test]
    fn failed_shootdown_keeps_remote_cpu_pending() {
        let mut tracked =
            TrackedTlb::new_with_callback(RecordingTlb::default(), 0, fail_shootdown);
        tracked.generation_mut().activate(0).unwrap();
        tracked.generation_mut().activate(2).unwrap();
        assert_eq!(tracked.invalidate_page(0x7000), Err(TlbError::HardwareFault));
        assert_eq!(tracked.generation().remote_pending(), 0b100);
        assert_eq!(tracked.remote_batch().pages(), &[0x7000]);
    }

    #[test]
    fn remote_work_stays_pending_without_a_real_hook() {
        let mut t = TrackedTlb::new(RecordingTlb::default(), 0);
        t.generation_mut().activate(0).unwrap();
        t.generation_mut().activate(2).unwrap();
        t.invalidate_page(0x4000).unwrap();
        assert_eq!(t.generation().remote_pending(), 0b100);
        assert_eq!(
            t.request_remote(&mut NoSmp),
            Err(ShootdownError::Unsupported)
        );
        assert_eq!(
            t.generation().remote_pending(),
            0b100,
            "refusal leaves it pending"
        );
        struct Rec(std::vec::Vec<(u8, u64)>);
        impl ShootdownHook for Rec {
            fn request(
                &mut self,
                cpus: u8,
                e: Epoch,
                b: &InvalidationBatch<REMOTE_BATCH>,
            ) -> Result<(), ShootdownError> {
                self.0.push((cpus, e.get() + b.len() as u64));
                Ok(())
            }
        }
        let mut hook = Rec(std::vec::Vec::new());
        assert_eq!(t.request_remote(&mut hook), Ok(true));
        assert_eq!(hook.0, [(0b100, 2)]);
        assert_eq!(
            t.generation().remote_pending(),
            0b100,
            "requested is not acknowledged"
        );
        t.acknowledge_remote(2).unwrap();
        assert!(t.remote_batch().is_empty());
        assert_eq!(t.request_remote(&mut hook), Ok(false));
    }
}
