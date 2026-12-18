//! Fixed-capacity ownership ledger for page-table frames.
//!
//! Every frame obtained from the `FrameSource` is recorded in exactly one place
//! before any fallible step can lose it:
//!   * `pending` — allocated but not (or no longer) a live table. It carries an
//!     explicit cleanup obligation until the source accepts the release.
//!   * `records` — a live table, in state `Registered` (frame + backend registration)
//!     or `BackendReleased` (registration dropped, frame release still owed).
//! A failure never forgets a record: it leaves the frame in one of these states so
//! cleanup can be retried. Retrying is idempotent.
use super::backend::{BackendError, PageTableMemory};
use super::frame_source::{FrameLease, FrameSource, FrameSourceError};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableToken {
    slot: u16,
    generation: u32,
    physical: u64,
    level: u8,
}
impl TableToken {
    pub const fn physical(self) -> u64 {
        self.physical
    }
    pub const fn level(self) -> u8 {
        self.level
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    Full,
    Stale,
    Referenced,
    InvalidFrame,
    Frame(FrameSourceError),
    Backend(BackendError),
    BadLevel,
    GenerationExhausted,
    CleanupPending,
}
/// Ownership state of a live table record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableState {
    /// Frame is leased and registered with the backend.
    Registered,
    /// Backend registration was dropped; only the frame release is still owed.
    BackendReleased,
}
#[derive(Clone, Copy)]
struct PendingLease {
    frame: FrameLease,
    release_backend: bool,
}
#[derive(Clone, Copy)]
struct Record {
    frame: FrameLease,
    generation: u32,
    level: u8,
    references: u16,
    state: TableState,
}
pub struct TableStore<F, const N: usize> {
    frames: F,
    records: [Option<Record>; N],
    generations: [u32; N],
    retired: [bool; N],
    pending: [Option<PendingLease>; N],
    stale_discharged: u32,
}
impl<F: FrameSource, const N: usize> TableStore<F, N> {
    pub const fn new(frames: F) -> Self {
        Self {
            frames,
            records: [None; N],
            generations: [1; N],
            retired: [false; N],
            pending: [None; N],
            stale_discharged: 0,
        }
    }
    /// Read access to the frame source, for ownership audits.
    pub fn frames(&self) -> &F {
        &self.frames
    }
    /// Mutable access to the frame source. Releasing a lease directly through it
    /// bypasses this ledger; it exists for the source's own configuration.
    pub fn frames_mut(&mut self) -> &mut F {
        &mut self.frames
    }
    fn pending_slot(&self) -> Result<usize, StoreError> {
        self.pending
            .iter()
            .position(Option::is_none)
            .ok_or(StoreError::Full)
    }
    fn remember_pending(&mut self, slot: usize, frame: FrameLease, release_backend: bool) {
        self.pending[slot] = Some(PendingLease {
            frame,
            release_backend,
        });
    }
    pub fn pending_count(&self) -> usize {
        self.pending.iter().filter(|x| x.is_some()).count()
    }
    /// True if a cleanup obligation for this physical frame is outstanding.
    pub fn pending_contains(&self, physical: u64) -> bool {
        self.pending
            .iter()
            .flatten()
            .any(|p| p.frame.physical() == physical)
    }
    /// Leases the source no longer recognised when their cleanup was retried. Each is
    /// nothing-to-free (a second release would be a double free) and is counted so the
    /// event stays auditable.
    pub const fn stale_discharged(&self) -> u32 {
        self.stale_discharged
    }
    pub fn ownership_state(&self, physical: u64) -> Option<TableState> {
        self.records
            .iter()
            .flatten()
            .find(|r| r.frame.physical() == physical)
            .map(|r| r.state)
    }
    /// Discharges one pending obligation. Idempotent: progress (backend already
    /// released) is remembered, and a lease the source no longer holds is counted
    /// rather than released twice.
    fn discharge<B: PageTableMemory>(&mut self, i: usize, b: &mut B) -> Result<(), StoreError> {
        let p = self.pending[i].ok_or(StoreError::Stale)?;
        if p.release_backend {
            b.release_table_checked(p.frame.physical())
                .map_err(StoreError::Backend)?;
            self.pending[i] = Some(PendingLease {
                frame: p.frame,
                release_backend: false,
            });
        }
        self.discharge_frame(i)
    }
    /// Frame half of a discharge: used directly for data frames, which never have a
    /// backend registration.
    fn discharge_frame(&mut self, i: usize) -> Result<(), StoreError> {
        let p = self.pending[i].ok_or(StoreError::Stale)?;
        match self.frames.release(p.frame) {
            Ok(()) => {}
            Err(FrameSourceError::Stale) => self.stale_discharged += 1,
            Err(e) => return Err(StoreError::Frame(e)),
        }
        self.pending[i] = None;
        Ok(())
    }
    /// Retries every pending obligation. All are attempted; the first error is returned.
    pub fn retry_pending<B: PageTableMemory>(&mut self, backend: &mut B) -> Result<(), StoreError> {
        let mut first = Ok(());
        for i in 0..N {
            if self.pending[i].is_some() {
                if let Err(e) = self.discharge(i, backend) {
                    if first.is_ok() {
                        first = Err(e);
                    }
                }
            }
        }
        first
    }
    /// Gives up an allocation that failed `reason`. The obligation was recorded when
    /// the frame was allocated, so a failed release leaves it pending.
    fn abort_allocation<B: PageTableMemory>(
        &mut self,
        slot: usize,
        b: &mut B,
        reason: StoreError,
    ) -> StoreError {
        match self.discharge(slot, b) {
            Ok(()) => reason,
            Err(_) => StoreError::CleanupPending,
        }
    }
    fn frame_is_acceptable(&self, frame: FrameLease) -> bool {
        frame.physical() != 0
            && frame.physical() & 4095 == 0
            && frame.physical() & !super::geometry::PHYS_ADDR_MASK == 0
            // A physical address alone is not proof of ownership. Validate the
            // allocator-issued lease immediately before handing it to the backend.
            && self.frames.validate(frame)
    }
    pub fn allocate<B: PageTableMemory>(
        &mut self,
        b: &mut B,
        level: u8,
    ) -> Result<TableToken, StoreError> {
        if !(1..=4).contains(&level) {
            return Err(StoreError::BadLevel);
        }
        if N > u16::MAX as usize + 1 {
            return Err(StoreError::Full);
        }
        let slot = self
            .records
            .iter()
            .enumerate()
            .position(|(i, r)| r.is_none() && !self.retired[i])
            .ok_or(StoreError::Full)?;
        let pending_slot = self.pending_slot()?;
        let frame = self.frames.allocate().map_err(StoreError::Frame)?;
        // Record the cleanup obligation before any further fallible step.
        self.remember_pending(pending_slot, frame, false);
        if !self.frame_is_acceptable(frame) {
            return Err(self.abort_allocation(pending_slot, b, StoreError::InvalidFrame));
        }
        if let Err(e) = b.zero_table_owned(frame.physical(), frame) {
            // Contract: a failed registration leaves the frame unregistered.
            return Err(self.abort_allocation(pending_slot, b, StoreError::Backend(e)));
        }
        let g = self.generations[slot];
        self.records[slot] = Some(Record {
            frame,
            generation: g,
            level,
            references: 1,
            state: TableState::Registered,
        });
        self.pending[pending_slot] = None;
        Ok(TableToken {
            slot: slot as u16,
            generation: g,
            physical: frame.physical(),
            level,
        })
    }
    fn index(&self, t: TableToken) -> Result<usize, StoreError> {
        let i = t.slot as usize;
        let r = self
            .records
            .get(i)
            .and_then(|x| *x)
            .ok_or(StoreError::Stale)?;
        if r.generation != t.generation || r.frame.physical() != t.physical || r.level != t.level {
            return Err(StoreError::Stale);
        }
        Ok(i)
    }
    pub fn retain(&mut self, t: TableToken) -> Result<(), StoreError> {
        let i = self.index(t)?;
        let r = self.records[i].as_mut().ok_or(StoreError::Stale)?;
        r.references = r.references.checked_add(1).ok_or(StoreError::Referenced)?;
        Ok(())
    }
    /// Completes the release of record `i`: backend registration first, then the
    /// frame. The record stays (with its progress) until both succeed, so a failure
    /// at either step can be retried without double-releasing.
    fn finish_record<B: PageTableMemory>(&mut self, i: usize, b: &mut B) -> Result<(), StoreError> {
        let r = self.records[i].ok_or(StoreError::Stale)?;
        if r.state == TableState::Registered {
            b.release_table_checked(r.frame.physical())
                .map_err(StoreError::Backend)?;
            if let Some(x) = self.records[i].as_mut() {
                x.state = TableState::BackendReleased;
            }
        }
        self.frames.release(r.frame).map_err(StoreError::Frame)?;
        self.records[i] = None;
        if let Some(g) = self.generations[i].checked_add(1) {
            self.generations[i] = g
        } else {
            self.retired[i] = true
        }
        Ok(())
    }
    pub fn release<B: PageTableMemory>(
        &mut self,
        b: &mut B,
        t: TableToken,
    ) -> Result<bool, StoreError> {
        let i = self.index(t)?;
        let r = self.records[i].ok_or(StoreError::Stale)?;
        if r.references > 1 {
            self.records[i]
                .as_mut()
                .ok_or(StoreError::Stale)?
                .references -= 1;
            return Ok(false);
        }
        self.finish_record(i, b)?;
        Ok(true)
    }
    pub fn token_for_physical(&self, p: u64) -> Option<TableToken> {
        self.records.iter().enumerate().find_map(|(i, r)| {
            r.filter(|x| x.frame.physical() == p).map(|x| TableToken {
                slot: i as u16,
                generation: x.generation,
                physical: p,
                level: x.level,
            })
        })
    }
    pub fn contains(&self, p: u64) -> bool {
        self.token_for_physical(p).is_some()
    }
    pub fn level_for_physical(&self, p: u64) -> Option<u8> {
        self.token_for_physical(p).map(|t| t.level())
    }
    pub fn live(&self) -> usize {
        self.records.iter().filter(|x| x.is_some()).count()
    }

    /// Number of table backend registrations already detached by a retryable H4 handoff.
    #[cfg(any(test, euk_h4_test))]
    pub fn backend_released_count(&self) -> usize {
        self.records
            .iter()
            .flatten()
            .filter(|record| record.state == TableState::BackendReleased)
            .count()
    }
    pub fn release_all<B: PageTableMemory>(&mut self, b: &mut B) -> Result<(), StoreError> {
        let pending = self.retry_pending(b);
        if self.records.iter().flatten().any(|r| r.references != 1) {
            return pending.and(Err(StoreError::Referenced));
        }
        let mut first = pending;
        for i in (0..N).rev() {
            if self.records[i].is_some() {
                if let Err(e) = self.finish_record(i, b) {
                    if first.is_ok() {
                        first = Err(e);
                    }
                }
            }
        }
        first
    }
    pub fn allocate_data_frame(&mut self) -> Result<FrameLease, StoreError> {
        let pending_slot = self.pending_slot()?;
        let l = self.frames.allocate().map_err(StoreError::Frame)?;
        self.remember_pending(pending_slot, l, false);
        if !self.frame_is_acceptable(l) {
            return Err(match self.discharge_frame(pending_slot) {
                Ok(()) => StoreError::InvalidFrame,
                Err(_) => StoreError::CleanupPending,
            });
        }
        self.pending[pending_slot] = None;
        Ok(l)
    }
    pub fn discard_data_frame(&mut self, lease: FrameLease) -> Result<(), StoreError> {
        if self
            .pending
            .iter()
            .flatten()
            .any(|p| p.frame.physical() == lease.physical())
        {
            return Err(StoreError::CleanupPending);
        }
        let pending_slot = self.pending_slot()?;
        match self.frames.release(lease) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.remember_pending(pending_slot, lease, false);
                Err(StoreError::Frame(error))
            }
        }
    }
    pub fn validate_data_frame(&self, l: FrameLease) -> bool {
        self.frames.validate(l)
    }
    pub fn release_data_frame(&mut self, l: FrameLease) -> Result<(), StoreError> {
        self.frames.release(l).map_err(StoreError::Frame)
    }
    pub fn check_invariants(&self) -> bool {
        self.records.iter().flatten().all(|r| {
            r.references > 0
                && r.frame.physical() != 0
                && r.frame.physical() & 4095 == 0
                && r.level >= 1
                && r.level <= 4
                && self.frames.validate(r.frame)
        }) && self
            .pending
            .iter()
            .flatten()
            .all(|p| p.frame.physical() & 4095 == 0 && self.frames.validate(p.frame))
            && self.records.iter().enumerate().all(|(i, a)| {
                a.is_none_or(|x| {
                    self.records[i + 1..]
                        .iter()
                        .flatten()
                        .all(|y| x.frame.physical() != y.frame.physical())
                        && self
                            .pending
                            .iter()
                            .flatten()
                            .all(|y| x.frame.physical() != y.frame.physical())
                })
            })
            && self.pending.iter().enumerate().all(|(i, a)| {
                a.is_none_or(|x| {
                    self.pending[i + 1..]
                        .iter()
                        .flatten()
                        .all(|y| x.frame.physical() != y.frame.physical())
                })
            })
    }
}

/// Consume a table store into the H2 handoff only after every backend registration
/// has been detached and every lease is proven unique, singular and unpinned.
/// Backend progress is stored in each record, so a failure returns the store for retry.
impl<'m, 'a, const R: usize, const A: usize, const H2N: usize, const SLOTS: usize, const N: usize>
    TableStore<super::h2_frame_source::H2FrameSource<'m, 'a, R, A, H2N, SLOTS>, N>
{
    #[cfg(any(test, euk_h4, euk_h4_test))]
    pub fn into_h2_handoff<B: PageTableMemory>(
        mut self,
        backend: &mut B,
    ) -> Result<super::h2_frame_source::H2FrameHandoff<'m, 'a, R, A, H2N, SLOTS>, (StoreError, Self)>
    {
        if self.pending_count() != 0 || !self.check_invariants() {
            return Err((StoreError::CleanupPending, self));
        }
        if self.records.iter().flatten().any(|r| r.references != 1) {
            return Err((StoreError::Referenced, self));
        }
        // Detach one backend resource at a time. Successful releases are persisted as
        // BackendReleased before the next fallible call, making retries idempotent.
        for i in 0..N {
            if let Some(record) = self.records[i] {
                if record.state == TableState::Registered {
                    if let Err(error) = backend.release_table_checked(record.frame.physical()) {
                        return Err((StoreError::Backend(error), self));
                    }
                    if let Some(current) = self.records[i].as_mut() {
                        current.state = TableState::BackendReleased;
                    }
                }
            }
        }
        if self
            .records
            .iter()
            .flatten()
            .any(|r| r.state != TableState::BackendReleased)
        {
            return Err((StoreError::Stale, self));
        }
        let count = self.live();
        let expected = self.records.iter().flatten().map(|r| r.frame);
        if !self.frames.validate_handoff(expected, count) {
            return Err((StoreError::InvalidFrame, self));
        }
        // The preflight borrows end here. No source slot or handle has moved before it.
        let Self { frames, .. } = self;
        Ok(frames.into_handoff_validated())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{backend::MockBackend, frame_source::MockFrames};
    use super::*;
    #[test]
    fn zero_failure_releases_frame_and_generation_rejects_stale_table() {
        let mut store = TableStore::<_, 1>::new(MockFrames::<2>::new(0x1000));
        let mut no_backend = MockBackend::<0>::new();
        assert_eq!(
            store.allocate(&mut no_backend, 1),
            Err(StoreError::Backend(BackendError::Capacity))
        );
        assert_eq!(store.live(), 0);
        let mut backend = MockBackend::<2>::new();
        let t = store.allocate(&mut backend, 1).unwrap();
        store.release(&mut backend, t).unwrap();
        assert_eq!(store.release(&mut backend, t), Err(StoreError::Stale));
        let next = store.allocate(&mut backend, 1).unwrap();
        assert_ne!(t.generation, next.generation);
    }
}
#[cfg(test)]
mod reference_tests {
    use super::super::{backend::MockBackend, frame_source::MockFrames};
    use super::*;
    #[test]
    fn retained_tables_cannot_be_torn_down_early() {
        let mut store = TableStore::<_, 1>::new(MockFrames::<2>::new(0x8000));
        let mut backend = MockBackend::<1>::new();
        let t = store.allocate(&mut backend, 4).unwrap();
        store.retain(t).unwrap();
        assert!(store.check_invariants());
        assert_eq!(store.release_all(&mut backend), Err(StoreError::Referenced));
        assert!(store.check_invariants());
        assert_eq!(store.release(&mut backend, t), Ok(false));
        assert!(store.check_invariants());
        assert_eq!(store.release(&mut backend, t), Ok(true));
        assert_eq!(store.live(), 0);
    }
}

#[cfg(test)]
mod pending_cleanup_tests {
    use super::super::{backend::MockBackend, frame_source::MockFrames};
    use super::*;

    #[test]
    fn failed_table_cleanup_remains_owned_and_can_be_retried() {
        let mut frames = MockFrames::<2>::new(0x1000);
        frames.fail_next_releases(1);
        let mut store = TableStore::<_, 1>::new(frames);
        let mut backend = MockBackend::<0>::new();

        assert_eq!(
            store.allocate(&mut backend, 1),
            Err(StoreError::CleanupPending)
        );
        assert_eq!(store.pending_count(), 1);
        assert!(store.check_invariants());
        assert_eq!(store.release_all(&mut backend), Ok(()));
        assert_eq!(store.pending_count(), 0);
        assert!(store.check_invariants());
    }

    #[test]
    fn failed_invalid_data_frame_cleanup_remains_owned_and_can_be_retried() {
        let mut frames = MockFrames::<2>::new(0);
        frames.fail_next_releases(1);
        let mut store = TableStore::<_, 1>::new(frames);

        assert_eq!(store.allocate_data_frame(), Err(StoreError::CleanupPending));
        assert_eq!(store.pending_count(), 1);
        assert!(store.check_invariants());
        store.retry_pending(&mut MockBackend::<1>::new()).unwrap();
        assert_eq!(store.pending_count(), 0);
        assert!(store.check_invariants());
    }
}
