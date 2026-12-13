//! Page-table memory access contract. Physical addresses are never dereferenced implicitly.
use super::frame_source::FrameLease;
/// Implementors must validate access to each physical table frame. A physical address is
/// not itself a pointer: no implementation may cast it and dereference it implicitly.
/// `zero_table` must initialize all 512 entries before the frame is published.
pub trait PageTableMemory {
    fn zero_table(&mut self, physical: u64) -> Result<(), BackendError>;

    /// Initializes and registers a page-table frame backed by a live ownership lease.
    ///
    /// Implementations must reject mismatched physical addresses. Failure must leave
    /// the frame unregistered and must not expose partially initialized table state.
    /// The caller must validate the lease with its FrameSource immediately beforehand.
    fn zero_table_owned(&mut self, physical: u64, lease: FrameLease) -> Result<(), BackendError> {
        let _ = (physical, lease);
        Err(BackendError::OwnershipRequired)
    }

    /// Reads one entry; indices outside `0..512` must be rejected.
    fn read_entry(&self, table: u64, index: usize) -> Result<u64, BackendError>;
    /// Writes one entry with architecture-appropriate ordering before TLB invalidation.
    /// A failed write must leave the entry unchanged.
    fn write_entry(&mut self, table: u64, index: usize, value: u64) -> Result<(), BackendError>;
    /// Drops host-side table metadata after the backing frame has been returned. Hardware backends may leave this as a no-op.
    fn release_table(&mut self, _physical: u64) {}

    /// Copies only the supervisor kernel-half PML4 entries from a verified template.
    /// Implementations must leave the destination unchanged on failure.
    fn copy_kernel_half(
        &mut self,
        _destination_root: u64,
        _source_root: u64,
    ) -> Result<(), BackendError> {
        Err(BackendError::OwnershipRequired)
    }

    /// Unregisters a table and reports failure. `TableStore` calls this *before* it
    /// returns the frame to its source, so a failure leaves the frame owned and the
    /// registration intact. Implementations must not report success while the table
    /// is still registered. The default forwards to the infallible `release_table`.
    fn release_table_checked(&mut self, physical: u64) -> Result<(), BackendError> {
        self.release_table(physical);
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendError {
    UnknownTable,
    Index,
    Capacity,
    InjectedFailure,
    OwnershipRequired,
    PhysicalMismatch,
    DuplicateTable,
    InvalidAddress,
}
/// Host-only deterministic backend. Each registered table is an explicit 512-entry array.
#[cfg(any(test, euk_h4_test))]
pub struct MockBackend<const N: usize> {
    tables: [Option<(u64, [u64; 512])>; N],
    fail_after: Option<usize>,
    fail_count: usize,
    writes: usize,
    fail_zero: super::frame_source::Inject,
    fail_release: super::frame_source::Inject,
}
#[cfg(any(test, euk_h4_test))]
impl<const N: usize> MockBackend<N> {
    pub const fn new() -> Self {
        Self {
            tables: [const { None }; N],
            fail_after: None,
            fail_count: 1,
            writes: 0,
            fail_zero: super::frame_source::Inject::after(0, 0),
            fail_release: super::frame_source::Inject::after(0, 0),
        }
    }
    pub fn fail_after_writes(&mut self, n: usize) {
        self.fail_writes(n, 1);
    }

    /// Seeds a read-only template table for host tests; it is not a live owned table.
    pub fn seed_table(
        &mut self,
        physical: u64,
        entries: [u64; 512],
    ) -> Result<(), BackendError> {
        if self.tables.iter().flatten().any(|table| table.0 == physical) {
            return Err(BackendError::DuplicateTable);
        }
        let slot = self.tables.iter_mut().find(|table| table.is_none())
            .ok_or(BackendError::Capacity)?;
        *slot = Some((physical, entries));
        Ok(())
    }
    /// After `n` further successful writes, fail the next `count` writes.
    pub fn fail_writes(&mut self, n: usize, count: usize) {
        self.fail_after = Some(n);
        self.fail_count = count;
        self.writes = 0;
    }
    /// Skip `skip` registrations, then fail the next `count` (`zero_table`).
    pub fn fail_zeroes(&mut self, skip: usize, count: usize) {
        self.fail_zero = super::frame_source::Inject::after(skip, count);
    }
    /// Skip `skip` checked releases, then fail the next `count`; the registration is
    /// retained on failure.
    pub fn fail_releases(&mut self, skip: usize, count: usize) {
        self.fail_release = super::frame_source::Inject::after(skip, count);
    }
    /// Cancel every pending injected fault (writes, zeroes, releases).
    pub fn clear_failures(&mut self) {
        self.fail_after = None;
        self.fail_zero = super::frame_source::Inject::after(0, 0);
        self.fail_release = super::frame_source::Inject::after(0, 0);
    }
    pub fn entry_raw(&self, table: u64, index: usize) -> u64 {
        self.tables
            .iter()
            .flatten()
            .find(|x| x.0 == table)
            .map(|x| x.1[index])
            .unwrap_or(u64::MAX)
    }
    pub fn is_registered(&self, table: u64) -> bool {
        self.tables.iter().flatten().any(|x| x.0 == table)
    }
    pub fn corrupt(&mut self, table: u64, index: usize, value: u64) -> Result<(), BackendError> {
        let t = self
            .tables
            .iter_mut()
            .flatten()
            .find(|x| x.0 == table)
            .ok_or(BackendError::UnknownTable)?;
        t.1[index] = value;
        Ok(())
    }
    pub fn table_count(&self) -> usize {
        self.tables.iter().filter(|x| x.is_some()).count()
    }
}
#[cfg(any(test, euk_h4_test))]
impl<const N: usize> PageTableMemory for MockBackend<N> {
    fn zero_table(&mut self, p: u64) -> Result<(), BackendError> {
        if self.fail_zero.fire() {
            return Err(BackendError::InjectedFailure);
        }
        if self.tables.iter().flatten().any(|x| x.0 == p) {
            return Err(BackendError::UnknownTable);
        }
        let s = self
            .tables
            .iter_mut()
            .find(|x| x.is_none())
            .ok_or(BackendError::Capacity)?;
        *s = Some((p, [0; 512]));
        Ok(())
    }
    fn zero_table_owned(&mut self, physical: u64, lease: FrameLease) -> Result<(), BackendError> {
        if physical != lease.physical() {
            return Err(BackendError::PhysicalMismatch);
        }
        self.zero_table(physical)
    }
    fn copy_kernel_half(
        &mut self,
        destination_root: u64,
        source_root: u64,
    ) -> Result<(), BackendError> {
        if destination_root == source_root {
            return Err(BackendError::InvalidAddress);
        }
        let source_index = self.tables.iter()
            .position(|table| table.is_some_and(|entry| entry.0 == source_root))
            .ok_or(BackendError::UnknownTable)?;
        let destination_index = self.tables.iter()
            .position(|table| table.is_some_and(|entry| entry.0 == destination_root))
            .ok_or(BackendError::UnknownTable)?;
        let mut upper = [0u64; 256];
        for (offset, index) in (256..512).enumerate() {
            let value = self.tables[source_index]
                .as_ref()
                .ok_or(BackendError::UnknownTable)?
                .1[index];
            if value & 1 != 0 && (value & (1 << 2) != 0 || value & (1 << 7) != 0) {
                return Err(BackendError::InvalidAddress);
            }
            upper[offset] = value;
        }
        let destination = self.tables[destination_index]
            .as_ref()
            .ok_or(BackendError::UnknownTable)?;
        if destination.1[256..512].iter().any(|entry| *entry != 0) {
            return Err(BackendError::InvalidAddress);
        }
        let destination = self.tables[destination_index]
            .as_mut()
            .ok_or(BackendError::UnknownTable)?;
        destination.1[256..512].copy_from_slice(&upper);
        Ok(())
    }

    fn read_entry(&self, p: u64, i: usize) -> Result<u64, BackendError> {
        if i >= 512 {
            return Err(BackendError::Index);
        }
        self.tables
            .iter()
            .flatten()
            .find(|x| x.0 == p)
            .map(|x| x.1[i])
            .ok_or(BackendError::UnknownTable)
    }
    fn release_table(&mut self, p: u64) {
        if let Some(i) = self.tables.iter().position(|x| x.is_some_and(|t| t.0 == p)) {
            self.tables[i] = None;
        }
    }
    fn release_table_checked(&mut self, p: u64) -> Result<(), BackendError> {
        if self.fail_release.fire() {
            return Err(BackendError::InjectedFailure);
        }
        self.release_table(p);
        Ok(())
    }
    fn write_entry(&mut self, p: u64, i: usize, v: u64) -> Result<(), BackendError> {
        if i >= 512 {
            return Err(BackendError::Index);
        }
        if self.fail_after.is_some_and(|n| self.writes >= n) {
            self.fail_count -= 1;
            if self.fail_count == 0 {
                self.fail_after = None;
            }
            return Err(BackendError::InjectedFailure);
        }
        let t = self
            .tables
            .iter_mut()
            .flatten()
            .find(|x| x.0 == p)
            .ok_or(BackendError::UnknownTable)?;
        t.1[i] = v;
        self.writes += 1;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kernel_half_copy_preserves_lower_half_and_rejects_user_entries() {
        let mut backend = MockBackend::<2>::new();
        let mut template = [0u64; 512];
        template[0] = 0x1003; // transitional identity entry: never copied.
        template[256] = 0x2003; // supervisor, present, writable.
        template[511] = 0x3001; // supervisor, present, read-only.
        backend.seed_table(0x1000, template).unwrap();
        backend.zero_table(0x2000).unwrap();
        backend.copy_kernel_half(0x2000, 0x1000).unwrap();
        assert_eq!(backend.read_entry(0x2000, 0), Ok(0));
        assert_eq!(backend.read_entry(0x2000, 256), Ok(0x2003));
        assert_eq!(backend.read_entry(0x2000, 511), Ok(0x3001));

        let mut invalid = [0u64; 512];
        invalid[300] = 0x4007; // user-accessible upper-half entry.
        backend.seed_table(0x3000, invalid).unwrap();
        backend.zero_table(0x4000).unwrap();
        assert_eq!(
            backend.copy_kernel_half(0x4000, 0x3000),
            Err(BackendError::InvalidAddress)
        );
        assert_eq!(backend.read_entry(0x4000, 300), Ok(0));
    }

    #[test]
    fn explicit_zero_initialization_and_bounds() {
        let mut b = MockBackend::<1>::new();
        b.zero_table(0x1000).unwrap();
        for i in 0..512 {
            assert_eq!(b.read_entry(0x1000, i), Ok(0));
        }
        assert_eq!(b.read_entry(0x1000, 512), Err(BackendError::Index));
        assert_eq!(b.zero_table(0x2000), Err(BackendError::Capacity));
    }
}
