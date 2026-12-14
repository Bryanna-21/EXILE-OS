//! Address-space page-table root and explicit lifecycle.
use super::{
    backend::PageTableMemory,
    entry::Entry,
    frame_source::{FrameLease, FrameSource},
    geometry::PHYS_ADDR_MASK,
    guard::GuardSet,
    table_store::{StoreError, TableStore, TableToken},
    tlb::TlbInvalidator,
};
use crate::page_perms::Perms;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmError {
    Inactive,
    Poisoned,
    AlreadyTornDown,
    Capacity,
    Unaligned,
    NonCanonical,
    OutsideLayout,
    Guarded,
    Overlap,
    NotMapped,
    Malformed,
    Permission,
    PhysicalAddress,
    Backend,
    Frame,
    Table,
    InvalidOwnership,
    TlbUncertain,
    MappingsRemain,
    FramesRemain,
    UnsupportedFeature,
    /// A failed transaction left cleanup owed; call `recover` (or `teardown`).
    CleanupPending,
    KernelTemplate,
    RootActive,
}
/// CPU paging capabilities supplied by the boot-time feature detector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VmConfig {
    pub nx_supported: bool,
    pub physical_address_bits: u8,
}
impl VmConfig {
    pub const fn new(nx_supported: bool, physical_address_bits: u8) -> Self {
        Self {
            nx_supported,
            physical_address_bits,
        }
    }
    fn validate(self) -> Result<(), VmError> {
        if self.physical_address_bits < 32
            || self.physical_address_bits > super::geometry::PHYS_ADDR_BITS
        {
            Err(VmError::UnsupportedFeature)
        } else {
            Ok(())
        }
    }
    pub const fn physical_limit(self) -> u64 {
        1u64 << self.physical_address_bits
    }
}
/// Immutable proof material copied from the active U2 kernel root.
///
/// # Safety
/// The caller must copy these entries from the currently active, fully verified U2
/// root. That root must map the current kernel code, stack, direct map and transitional
/// identity window, and its shared page-table frames must remain alive for the entire
/// lifetime of every VM that installs this template.
#[derive(Clone)]
pub struct KernelRootTemplate {
    source_root: u64,
    identity_entry: u64,
    kernel_half: [u64; 256],
}

impl KernelRootTemplate {
    /// # Safety
    /// identity_entry and kernel_half must be exact entries read from source_root
    /// while it is the active, verified kernel CR3. The caller guarantees the mappings
    /// remain live and supervisor-only for the new address space's lifetime.
    pub unsafe fn from_active_root(
        source_root: u64,
        identity_entry: u64,
        kernel_half: [u64; 256],
        physical_limit: u64,
    ) -> Result<Self, VmError> {
        if source_root == 0
            || source_root & 4095 != 0
            || source_root
                .checked_add(4096)
                .is_none_or(|end| end > physical_limit)
        {
            return Err(VmError::KernelTemplate);
        }
        const ROOT_FLAGS: u64 = 1 | (1 << 1) | (1 << 5) | (1 << 6);
        let identity = Entry::parse(identity_entry, 4).map_err(|_| VmError::KernelTemplate)?;
        if identity.user()
            || identity_entry & !(PHYS_ADDR_MASK | ROOT_FLAGS) != 0
            || identity.physical().map_err(|_| VmError::KernelTemplate)? >= physical_limit
        {
            return Err(VmError::KernelTemplate);
        }
        let mut required = [false; 3];
        for (index, raw) in kernel_half.iter().copied().enumerate() {
            if raw == 0 {
                continue;
            }
            let entry = Entry::parse(raw, 4).map_err(|_| VmError::KernelTemplate)?;
            if entry.user()
                || raw & !(PHYS_ADDR_MASK | ROOT_FLAGS) != 0
                || entry.physical().map_err(|_| VmError::KernelTemplate)? >= physical_limit
            {
                return Err(VmError::KernelTemplate);
            }
            let Some(required_index) = [272usize, 286, 511]
                .iter()
                .position(|slot| index == *slot - 256)
            else {
                return Err(VmError::KernelTemplate);
            };
            required[required_index] = true;
        }
        if required.iter().any(|present| !present) {
            return Err(VmError::KernelTemplate);
        }
        Ok(Self {
            source_root,
            identity_entry,
            kernel_half,
        })
    }

    pub const fn source_root(&self) -> u64 {
        self.source_root
    }
    pub const fn identity_entry(&self) -> u64 {
        self.identity_entry
    }
    pub fn kernel_half(&self) -> &[u64; 256] {
        &self.kernel_half
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapOwnership {
    Borrowed,
    Owned(FrameLease),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MappingRecord {
    pub virtual_address: u64,
    pub physical_address: u64,
    pub permissions: Perms,
    pub ownership: MapOwnership,
    pub huge: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnmappedPage {
    pub virtual_address: u64,
    pub physical_address: u64,
    pub permissions: Perms,
    pub ownership: MapOwnership,
}
/// One unit of cleanup a failed transaction still owes. Obligations are recorded
/// *before* the transaction gives up, and are removed only after the step they
/// describe has been performed and verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Obligation {
    /// Entry `index` of `table` must end up as `to`; it may currently hold `from`.
    Write {
        table: u64,
        index: usize,
        from: u64,
        to: u64,
        /// True when the write changes what the hardware may reach (an unlink, or a
        /// restored parent link): a local full flush must follow before reclaiming.
        flush: bool,
    },
    /// A local full TLB flush must complete after the writes and before any
    /// detached frame is reclaimed. (Local CPU only; not an SMP shootdown.)
    Flush,
    /// A detached table whose frame must still be returned.
    Release(TableToken),
}
/// Maximum obligations one transaction can create is 8 (map_4k: 1 leaf unlink +
/// 3 parent unlinks + flush + 3 releases); a transaction only starts on a healthy VM.
pub(super) const RECOVERY_CAP: usize = 16;
/// Observable health of the VM. `Poisoned` means page-table reachability may be
/// uncertain; `CleanupPending` means reachability is known but frames are still owed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmHealth {
    Healthy,
    CleanupPending,
    Poisoned,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecoveryReport {
    pub writes: usize,
    pub flushes: usize,
    pub releases: usize,
}
/// Owns one non-shared four-level root. The backend controls how physical table memory is accessed.
pub struct PageTableVm<
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    const TABLES: usize,
    const MAPS: usize,
> {
    pub(super) store: TableStore<F, TABLES>,
    pub(super) backend: B,
    pub(super) tlb: T,
    pub(super) root: TableToken,
    pub(super) config: VmConfig,
    pub(super) kernel_template_source: Option<u64>,
    pub(super) root_loaded: bool,
    pub(super) mappings: [Option<MappingRecord>; MAPS],
    pub(super) mapping_len: usize,
    pub(super) data_frames: [Option<FrameLease>; MAPS],
    pub(super) data_frame_len: usize,
    pub(super) guards: GuardSet<MAPS>,
    pub(super) active: bool,
    pub(super) poisoned: bool,
    pub(super) recovery: [Option<Obligation>; RECOVERY_CAP],
    pub(super) recovery_overflow: bool,
}

/// Owns all resources supplied to a failed address-space construction.
pub struct VmCreateError<F, B, T, const TABLES: usize> {
    error: VmError,
    store_error: Option<StoreError>,
    store: TableStore<F, TABLES>,
    backend: B,
    tlb: T,
}

impl<F, B, T, const TABLES: usize> core::fmt::Debug for VmCreateError<F, B, T, TABLES> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("VmCreateError")
            .field("error", &self.error)
            .field("store_error", &self.store_error)
            .finish_non_exhaustive()
    }
}

impl<F, B, T, const TABLES: usize> VmCreateError<F, B, T, TABLES> {
    fn new(
        error: VmError,
        store_error: Option<StoreError>,
        store: TableStore<F, TABLES>,
        backend: B,
        tlb: T,
    ) -> Self {
        Self {
            error,
            store_error,
            store,
            backend,
            tlb,
        }
    }

    pub const fn kind(&self) -> VmError {
        self.error
    }

    pub const fn store_error(&self) -> Option<StoreError> {
        self.store_error
    }

    pub fn into_parts(self) -> (VmError, Option<StoreError>, TableStore<F, TABLES>, B, T) {
        (
            self.error,
            self.store_error,
            self.store,
            self.backend,
            self.tlb,
        )
    }
}

impl<F: FrameSource, B: PageTableMemory, T, const TABLES: usize> VmCreateError<F, B, T, TABLES> {
    /// Retry releasing every pending lease and live table record.
    pub fn retry_cleanup(&mut self) -> Result<(), VmError> {
        self.store
            .release_all(&mut self.backend)
            .map_err(|_| VmError::Frame)
    }

    pub fn pending_cleanup_count(&self) -> usize {
        self.store.pending_count()
    }

    pub fn live_table_count(&self) -> usize {
        self.store.live()
    }
}

impl<F: FrameSource, B: PageTableMemory, T: TlbInvalidator, const TABLES: usize, const MAPS: usize>
    PageTableVm<F, B, T, TABLES, MAPS>
{
    pub fn new(
        frames: F,
        mut backend: B,
        tlb: T,
        config: VmConfig,
    ) -> Result<Self, VmCreateError<F, B, T, TABLES>> {
        let mut store = TableStore::new(frames);

        if let Err(error) = config.validate() {
            return Err(VmCreateError::new(error, None, store, backend, tlb));
        }

        let root = match store.allocate(&mut backend, 4) {
            Ok(root) => root,
            Err(store_error) => {
                let error = match store_error {
                    StoreError::CleanupPending | StoreError::Frame(_) => VmError::Frame,
                    StoreError::Backend(_) => VmError::Backend,
                    _ => VmError::Table,
                };
                return Err(VmCreateError::new(
                    error,
                    Some(store_error),
                    store,
                    backend,
                    tlb,
                ));
            }
        };

        if root
            .physical()
            .checked_add(super::geometry::PAGE_SIZE)
            .is_none_or(|end| end > config.physical_limit())
        {
            // If release fails, the live root record remains in the returned store.
            let _ = store.release(&mut backend, root);
            return Err(VmCreateError::new(
                VmError::PhysicalAddress,
                None,
                store,
                backend,
                tlb,
            ));
        }

        Ok(Self {
            store,
            backend,
            tlb,
            root,
            config,
            kernel_template_source: None,
            root_loaded: false,
            mappings: [None; MAPS],
            mapping_len: 0,
            data_frames: [None; MAPS],
            data_frame_len: 0,
            guards: GuardSet::new(),
            active: true,
            poisoned: false,
            recovery: [None; RECOVERY_CAP],
            recovery_overflow: false,
        })
    }
    pub(super) fn ensure_active(&self) -> Result<(), VmError> {
        if self.poisoned {
            return Err(VmError::Poisoned);
        }
        if self.outstanding_obligations() != 0 {
            return Err(VmError::CleanupPending);
        }
        if !self.active {
            return Err(VmError::Inactive);
        }
        Ok(())
    }
    pub fn health(&self) -> VmHealth {
        if self.poisoned {
            VmHealth::Poisoned
        } else if self.outstanding_obligations() != 0 {
            VmHealth::CleanupPending
        } else {
            VmHealth::Healthy
        }
    }
    /// Cleanup still owed: ledger obligations plus leases the store failed to return.
    pub fn outstanding_obligations(&self) -> usize {
        self.recovery.iter().flatten().count() + self.store.pending_count()
    }
    /// Obligations owed by a failed page-table transaction (excludes store leases).
    pub fn ledger_len(&self) -> usize {
        self.recovery.iter().flatten().count()
    }
    /// Ends a successful transaction: its write-ahead obligations are discharged.
    pub(super) fn commit_transaction(&mut self) {
        self.recovery = [None; RECOVERY_CAP];
        self.poisoned = false;
    }
    /// Records an obligation. Writes poison the VM (reachability uncertain) until
    /// they are verified, and always imply a flush.
    pub(super) fn owe(&mut self, o: Obligation) {
        if let Obligation::Write { flush, .. } = o {
            self.poisoned = true;
            if flush
                && !self
                    .recovery
                    .iter()
                    .flatten()
                    .any(|x| *x == Obligation::Flush)
            {
                self.owe(Obligation::Flush);
            }
        }
        if o == Obligation::Flush {
            self.poisoned = true;
        }
        match self.recovery.iter().position(Option::is_none) {
            Some(i) => self.recovery[i] = Some(o),
            None => {
                // Unreachable by construction (see RECOVERY_CAP). If it ever happened,
                // refuse all further recovery rather than lose an obligation.
                self.poisoned = true;
                self.recovery_overflow = true;
            }
        }
    }
    /// Verified single-entry settle: reads, writes if needed, and reads back.
    fn settle_write(
        &mut self,
        table: u64,
        index: usize,
        from: u64,
        to: u64,
    ) -> Result<(), VmError> {
        let cur = self
            .backend
            .read_entry(table, index)
            .map_err(|_| VmError::Backend)?;
        if cur == to {
            return Ok(());
        }
        if cur != from {
            return Err(VmError::Malformed);
        }
        self.backend
            .write_entry(table, index, to)
            .map_err(|_| VmError::Backend)?;
        match self.backend.read_entry(table, index) {
            Ok(x) if x == to => Ok(()),
            _ => Err(VmError::Backend),
        }
    }
    /// Completes every outstanding obligation: verified writes, then a local flush,
    /// then releases. Idempotent and safe to retry: finished steps are removed, a
    /// release the store reports as already done (stale token) is not repeated, and
    /// a healthy VM returns an empty report.
    pub fn recover(&mut self) -> Result<RecoveryReport, VmError> {
        if self.recovery_overflow {
            return Err(VmError::Poisoned);
        }
        let mut report = RecoveryReport::default();
        let mut result = Ok(());
        for i in 0..RECOVERY_CAP {
            if let Some(Obligation::Write {
                table,
                index,
                from,
                to,
                ..
            }) = self.recovery[i]
            {
                match self.settle_write(table, index, from, to) {
                    Ok(()) => {
                        self.recovery[i] = None;
                        report.writes += 1;
                    }
                    Err(e) => result = result.and(Err(e)),
                }
            }
        }
        result?;
        for i in 0..RECOVERY_CAP {
            if self.recovery[i] == Some(Obligation::Flush) {
                self.tlb
                    .invalidate_all()
                    .map_err(|_| VmError::TlbUncertain)?;
                self.recovery[i] = None;
                report.flushes += 1;
            }
        }
        // Every write is verified and flushed: reachability is certain again.
        self.poisoned = false;
        for i in 0..RECOVERY_CAP {
            if let Some(Obligation::Release(token)) = self.recovery[i] {
                match self.store.release(&mut self.backend, token) {
                    Ok(true) | Err(StoreError::Stale) => {
                        self.recovery[i] = None;
                        report.releases += 1;
                    }
                    Ok(false) | Err(_) => result = Err(VmError::Table),
                }
            }
        }
        if self.store.retry_pending(&mut self.backend).is_err() {
            result = result.and(Err(VmError::Frame));
        }
        result.map(|()| report)
    }
    /// Gives up a failed transaction. Obligations must already be recorded; this
    /// attempts them once and reports the original error only if the result was
    /// verified. Otherwise the VM stays poisoned (`TlbUncertain`) or cleanup-pending
    /// (`Table`), with everything needed to finish retained.
    pub(super) fn abort_transaction<R>(&mut self, error: VmError) -> Result<R, VmError> {
        match self.recover() {
            Ok(_) => Err(error),
            Err(_) if self.poisoned => Err(VmError::TlbUncertain),
            Err(e) => Err(e),
        }
    }

    pub fn retry_pending_cleanup(&mut self) -> Result<(), VmError> {
        self.recover().map(|_| ())
    }
    pub fn pending_cleanup_count(&self) -> usize {
        self.store.pending_count()
    }
    pub const fn root_physical(&self) -> u64 {
        self.root.physical()
    }
    pub const fn kernel_template_source(&self) -> Option<u64> {
        self.kernel_template_source
    }

    /// Records that this root has been loaded into CR3.
    ///
    /// # Safety
    /// The caller must have loaded this VM's root into the local CPU's CR3 and
    /// must keep the VM alive until mark_root_unloaded is called after switching away.
    pub fn mark_root_loaded(&mut self) -> Result<(), VmError> {
        self.ensure_active()?;
        if self.root_loaded {
            return Err(VmError::RootActive);
        }
        self.root_loaded = true;
        Ok(())
    }

    /// Records that execution has switched away from this root.
    ///
    /// # Safety
    /// The caller must have restored a different, valid CR3 and completed the
    /// local invalidation/flush required before this root can be reclaimed.
    pub unsafe fn mark_root_unloaded(&mut self) -> Result<(), VmError> {
        if !self.root_loaded {
            return Err(VmError::Inactive);
        }
        self.root_loaded = false;
        Ok(())
    }

    /// Installs shared, supervisor-only U2 mappings before any user mappings exist.
    /// The shared identity and kernel page-table subtrees are borrowed and are never
    /// registered with or released by this VM's TableStore.
    pub fn install_kernel_template(
        &mut self,
        template: &KernelRootTemplate,
    ) -> Result<(), VmError> {
        self.ensure_active()?;
        if self.root_loaded
            || self.kernel_template_source.is_some()
            || self.mapping_len != 0
            || self.data_frame_len != 0
            || self.store.live() != 1
        {
            return Err(VmError::KernelTemplate);
        }
        let root = self.root.physical();
        if template.source_root == root {
            return Err(VmError::KernelTemplate);
        }
        for index in 0..512 {
            if self
                .backend
                .read_entry(root, index)
                .map_err(|_| VmError::Backend)?
                != 0
            {
                return Err(VmError::KernelTemplate);
            }
        }
        let mut writes = [(0usize, 0u64); 4];
        let mut count = 0usize;
        writes[count] = (0, template.identity_entry);
        count += 1;
        for (offset, raw) in template.kernel_half.iter().copied().enumerate() {
            if raw != 0 {
                writes[count] = (256 + offset, raw);
                count += 1;
            }
        }
        for (index, raw) in writes[..count].iter().copied() {
            self.owe(Obligation::Write {
                table: root,
                index,
                from: 0,
                to: raw,
                flush: false,
            });
            let written = self.backend.write_entry(root, index, raw).is_ok();
            let verified =
                matches!(self.backend.read_entry(root, index), Ok(actual) if actual == raw);
            if !written || !verified {
                return match self.recover() {
                    Ok(_) => Err(VmError::Backend),
                    Err(_) => Err(VmError::Poisoned),
                };
            }
        }
        self.kernel_template_source = Some(template.source_root);
        self.commit_transaction();
        Ok(())
    }
    pub const fn mapping_count(&self) -> usize {
        self.mapping_len
    }
    pub fn backend(&self) -> &B {
        &self.backend
    }
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }
    /// Mutable access to the frame source (fault-injection arming in tests).
    #[cfg(test)]
    pub(crate) fn frames_mut(&mut self) -> &mut F {
        self.store.frames_mut()
    }
    /// Read-only view of the TLB dependency (F4 reads its generation counters).
    pub fn tlb(&self) -> &T {
        &self.tlb
    }
    pub fn tlb_mut(&mut self) -> &mut T {
        &mut self.tlb
    }
    pub fn allocate_frame(&mut self) -> Result<FrameLease, VmError> {
        self.ensure_active()?;
        let slot = self
            .data_frames
            .iter()
            .position(Option::is_none)
            .ok_or(VmError::Capacity)?;
        let lease = self
            .store
            .allocate_data_frame()
            .map_err(|_| VmError::Frame)?;
        if lease
            .physical()
            .checked_add(super::geometry::PAGE_SIZE)
            .is_none_or(|end| end > self.config.physical_limit())
        {
            return Err(match self.store.discard_data_frame(lease) {
                Ok(()) => VmError::PhysicalAddress,
                // The lease stays recorded as a pending obligation in the store.
                Err(_) => VmError::Frame,
            });
        }
        self.data_frames[slot] = Some(lease);
        self.data_frame_len += 1;
        Ok(lease)
    }
    /// Data frames the VM still tracks (mapped or not), for owners that must account
    /// for every frame, for example after a failed release.
    pub fn data_frames(&self) -> impl Iterator<Item = FrameLease> + '_ {
        self.data_frames.iter().filter_map(|l| *l)
    }

    /// Confirms that this VM still tracks the lease and its allocator token is live.
    pub fn validate_data_frame(&self, l: FrameLease) -> bool {
        self.data_frames.iter().any(|entry| *entry == Some(l)) && self.store.validate_data_frame(l)
    }
    pub fn release_frame(&mut self, l: FrameLease) -> Result<(), VmError> {
        self.ensure_active()?;
        let slot = self
            .data_frames
            .iter()
            .position(|x| *x == Some(l))
            .ok_or(VmError::InvalidOwnership)?;
        if self.mappings.iter().flatten().any(|m| {
            let size = if m.huge {
                super::geometry::HUGE_2M
            } else {
                super::geometry::PAGE_SIZE
            };
            l.physical() >= m.physical_address && l.physical() < m.physical_address + size
        }) {
            return Err(VmError::InvalidOwnership);
        }
        self.store
            .release_data_frame(l)
            .map_err(|_| VmError::Frame)?;
        self.data_frames[slot] = None;
        self.data_frame_len -= 1;
        Ok(())
    }
    pub fn reserve_guard(&mut self, start: u64, end: u64) -> Result<(), VmError> {
        if !self.active {
            return Err(VmError::Inactive);
        }
        if start >= end
            || !super::geometry::is_canonical(start)
            || !super::geometry::is_canonical(end - 1)
        {
            return Err(VmError::NonCanonical);
        }
        if start < super::geometry::USER_CANONICAL_END && end > super::geometry::USER_CANONICAL_END
        {
            return Err(VmError::NonCanonical);
        }
        self.guards
            .reserve(start, end)
            .map_err(|_| VmError::Guarded)
    }
    /// Releases a reservation made by `reserve_guard`. Only the exact start address
    /// of a reservation is accepted; mappings are unaffected.
    pub fn release_guard(&mut self, start: u64) -> Result<(), VmError> {
        if !self.active {
            return Err(VmError::Inactive);
        }
        self.guards.remove(start).map_err(|_| VmError::NotMapped)
    }

    /// Returns whether a guard reservation with this exact start still exists.
    pub fn guard_reserved(&self, start: u64) -> bool {
        self.guards.iter().any(|guard| guard.start == start)
    }
    pub fn mappings(&self) -> impl Iterator<Item = &MappingRecord> {
        self.mappings.iter().filter_map(Option::as_ref)
    }
    pub fn teardown(&mut self) -> Result<(), VmError> {
        if self.root_loaded {
            return Err(VmError::RootActive);
        }
        if self.outstanding_obligations() != 0 || self.recovery_overflow {
            // Finish (and verify) owed cleanup first. A poisoned VM that cannot be
            // recovered is never torn down.
            if self.recover().is_err() {
                return Err(if self.poisoned {
                    VmError::Poisoned
                } else {
                    VmError::Table
                });
            }
        }
        if self.poisoned {
            return Err(VmError::Poisoned);
        }
        if !self.active {
            return Err(VmError::AlreadyTornDown);
        }
        if self.mapping_len != 0 {
            return Err(VmError::MappingsRemain);
        }
        if self.data_frame_len != 0 {
            return Err(VmError::FramesRemain);
        }
        self.tlb
            .invalidate_all()
            .map_err(|_| VmError::TlbUncertain)?;
        self.store
            .release_all(&mut self.backend)
            .map_err(|_| VmError::Table)?;
        self.active = false;
        Ok(())
    }
    pub(super) fn mapping_slot(&self, v: u64) -> Option<usize> {
        self.mappings
            .iter()
            .position(|x| x.is_some_and(|m| m.virtual_address == v))
    }
    pub(super) fn free_mapping_slot(&self) -> Result<usize, VmError> {
        self.mappings
            .iter()
            .position(Option::is_none)
            .ok_or(VmError::Capacity)
    }
    pub(super) fn empty_window(&self, count: usize, allow: usize) -> Option<usize> {
        if count > MAPS {
            return None;
        }
        (0..=MAPS - count)
            .find(|&start| (start..start + count).all(|i| self.mappings[i].is_none() || i == allow))
    }
    pub(super) fn table_frame_valid(&self, token: TableToken) -> bool {
        let physical = token.physical();

        physical != 0
            && physical & (super::geometry::PAGE_SIZE - 1) == 0
            && physical & !super::geometry::PHYS_ADDR_MASK == 0
            && physical
                .checked_add(super::geometry::PAGE_SIZE)
                .is_some_and(|end| end <= self.config.physical_limit())
            && self.store.token_for_physical(physical) == Some(token)
    }

    pub(super) fn record(&mut self, i: usize, m: MappingRecord) {
        self.mappings[i] = Some(m);
        self.mapping_len += 1;
    }
    pub(super) fn forget(&mut self, i: usize) -> Option<MappingRecord> {
        let m = self.mappings[i].take();
        if m.is_some() {
            self.mapping_len -= 1;
        }
        m
    }
    pub fn audit(&self) -> Result<super::audit::AuditReport, VmError> {
        super::audit::audit(self)
    }
}

/// A failed consuming handoff returns the complete VM. Backend detach progress is
/// retained in TableStore::BackendReleased and can be retried with this same value.
pub struct VmHandoffFailure<VM> {
    pub error: VmError,
    pub vm: VM,
}

/// E3-to-H3 handoff is specialized to the real H2-backed frame source. Other
/// FrameSource implementations retain the ordinary teardown API and cannot be
/// promoted into H2 ownership handles.
impl<
    'm,
    'a,
    const R: usize,
    const A: usize,
    const H2N: usize,
    const SLOTS: usize,
    B: PageTableMemory,
    T: TlbInvalidator,
    const TABLES: usize,
    const MAPS: usize,
> PageTableVm<super::h2_frame_source::H2FrameSource<'m, 'a, R, A, H2N, SLOTS>, B, T, TABLES, MAPS>
{
    #[cfg(any(test, euk_h4, euk_h4_test))]
    pub fn into_h2_handoff(
        mut self,
    ) -> Result<
        super::h2_frame_source::H2FrameHandoff<'m, 'a, R, A, H2N, SLOTS>,
        VmHandoffFailure<Self>,
    > {
        if self.poisoned || self.recovery_overflow || self.outstanding_obligations() != 0 {
            return Err(VmHandoffFailure {
                error: VmError::CleanupPending,
                vm: self,
            });
        }
        if !self.active {
            return Err(VmHandoffFailure {
                error: VmError::AlreadyTornDown,
                vm: self,
            });
        }
        if self.root_loaded {
            return Err(VmHandoffFailure {
                error: VmError::RootActive,
                vm: self,
            });
        }
        if self.kernel_template_source.is_some() {
            return Err(VmHandoffFailure {
                error: VmError::KernelTemplate,
                vm: self,
            });
        }
        if self.mapping_len != 0 {
            return Err(VmHandoffFailure {
                error: VmError::MappingsRemain,
                vm: self,
            });
        }
        if self.data_frame_len != 0 || self.data_frames.iter().any(Option::is_some) {
            return Err(VmHandoffFailure {
                error: VmError::FramesRemain,
                vm: self,
            });
        }
        if self.store.pending_count() != 0 {
            return Err(VmHandoffFailure {
                error: VmError::CleanupPending,
                vm: self,
            });
        }
        if self.tlb.invalidate_all().is_err() {
            return Err(VmHandoffFailure {
                error: VmError::TlbUncertain,
                vm: self,
            });
        }
        let PageTableVm {
            store,
            mut backend,
            tlb,
            root,
            config,
            kernel_template_source,
            root_loaded,
            mappings,
            mapping_len,
            data_frames,
            data_frame_len,
            guards,
            active,
            poisoned,
            recovery,
            recovery_overflow,
        } = self;
        match store.into_h2_handoff(&mut backend) {
            Ok(handoff) => Ok(handoff),
            Err((_, store)) => Err(VmHandoffFailure {
                error: VmError::Table,
                vm: PageTableVm {
                    store,
                    backend,
                    tlb,
                    root,
                    config,
                    kernel_template_source,
                    root_loaded,
                    mappings,
                    mapping_len,
                    data_frames,
                    data_frame_len,
                    guards,
                    active,
                    poisoned,
                    recovery,
                    recovery_overflow,
                },
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{backend::MockBackend, frame_source::MockFrames, tlb::MockTlb};
    use super::*;
    use crate::page_perms::Perms;
    type TestVm = PageTableVm<MockFrames<32>, MockBackend<32>, MockTlb, 32, 520>;
    const CFG: VmConfig = VmConfig::new(true, 52);
    fn new_vm() -> TestVm {
        PageTableVm::new(
            MockFrames::new(0x10_0000),
            MockBackend::new(),
            MockTlb::new(),
            CFG,
        )
        .unwrap()
    }
    fn rw() -> Perms {
        Perms {
            read: true,
            write: true,
            execute: false,
            user: true,
        }
    }
    #[test]
    fn maps_translates_and_unmaps_four_level_path() {
        let mut vm = new_vm();
        for i in 0..512 {
            assert_eq!(vm.backend.read_entry(vm.root_physical(), i).unwrap(), 0);
        }
        vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed)
            .unwrap();
        let t = vm.translate(0x4abc).unwrap();
        assert_eq!(t.physical, 0x9abc);
        assert!(t.permissions.write);
        assert!(!t.permissions.execute);
        assert_eq!(vm.audit().unwrap().tables, 4);
        let gone = vm.unmap_4k(0x4000).unwrap();
        assert_eq!(gone.physical_address, 0x9000);
        assert_eq!(vm.mapping_count(), 0);
        assert_eq!(vm.audit().unwrap().tables, 1);
        assert_eq!(
            vm.store.live(),
            1,
            "only root table remains; borrowed leaf frame was not released"
        );
    }
    #[test]
    fn failed_4k_unmap_retains_detached_tables_for_teardown_retry() {
        let mut frames = MockFrames::<32>::new(0x10_0000);
        frames.fail_next_releases(1);

        let mut vm: TestVm =
            PageTableVm::new(frames, MockBackend::new(), MockTlb::new(), CFG).unwrap();

        vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed)
            .unwrap();

        assert_eq!(vm.unmap_4k(0x4000), Err(VmError::Table));
        assert_eq!(vm.mapping_count(), 0);

        // Cleanup attempts every detached table; only the one whose release failed is
        // still owed. It is recorded in the ledger and the VM says so explicitly.
        assert_eq!(vm.store.live(), 2);
        assert_eq!(vm.health(), VmHealth::CleanupPending);
        assert_eq!(vm.ledger_len(), 1);
        assert_eq!(vm.audit(), Err(VmError::Malformed));
        assert_eq!(
            vm.map_4k(0x8000, 0x9000, rw(), MapOwnership::Borrowed),
            Err(VmError::CleanupPending)
        );

        // Teardown completes the owed cleanup first; a second one is rejected.
        vm.teardown().unwrap();
        assert_eq!(vm.store.live(), 0);
        assert_eq!(vm.teardown(), Err(VmError::AlreadyTornDown));
    }

    #[test]
    fn user_permission_is_propagated_through_every_level() {
        let mut vm = new_vm();
        let p = Perms {
            read: true,
            write: false,
            execute: true,
            user: true,
        };
        vm.map_4k(0x40_0000, 0x80_0000, p, MapOwnership::Borrowed)
            .unwrap();
        let t = vm.translate(0x40_0123).unwrap();
        assert!(t.permissions.user);
        assert!(!t.permissions.write);
        assert!(t.permissions.execute);
    }
    #[test]
    fn guard_and_wx_rejections_leave_tables_unchanged() {
        let mut vm = new_vm();
        vm.reserve_guard(0x8000, 0x9000).unwrap();
        assert_eq!(
            vm.map_4k(0x8000, 0xa000, rw(), MapOwnership::Borrowed),
            Err(VmError::Guarded)
        );
        let wx = Perms {
            read: true,
            write: true,
            execute: true,
            user: false,
        };
        assert_eq!(
            vm.map_4k(0xffff_8000_0000_4000, 0xa000, wx, MapOwnership::Borrowed),
            Err(VmError::Permission)
        );
        assert_eq!(vm.store.live(), 1);
    }
    #[test]
    fn owned_leaf_frame_is_returned_not_implicitly_freed() {
        let mut vm = new_vm();
        let frame = vm.allocate_frame().unwrap();
        let phys = frame.physical();
        vm.map_4k(0x4000, phys, rw(), MapOwnership::Owned(frame))
            .unwrap();
        let out = vm.unmap_4k(0x4000).unwrap();
        assert_eq!(out.ownership, MapOwnership::Owned(frame));
        vm.release_frame(frame).unwrap();
    }
    #[test]
    fn backend_write_failure_rolls_back_intermediate_tables_and_can_retry() {
        let mut vm = new_vm();
        vm.backend.fail_after_writes(2);
        assert_eq!(
            vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed),
            Err(VmError::Backend)
        );
        assert_eq!(vm.store.live(), 1);
        assert_eq!(vm.backend.table_count(), 1);
        assert_eq!(vm.mapping_count(), 0);
        vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed)
            .unwrap();
        assert_eq!(vm.translate(0x4000).unwrap().physical, 0x9000);
    }
    #[test]
    fn table_pool_exhaustion_rolls_back_all_intermediate_allocations() {
        let mut vm: PageTableVm<MockFrames<8>, MockBackend<8>, MockTlb, 2, 4> = PageTableVm::new(
            MockFrames::new(0x20_0000),
            MockBackend::new(),
            MockTlb::new(),
            CFG,
        )
        .unwrap();
        assert_eq!(
            vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed),
            Err(VmError::Capacity)
        );
        assert_eq!(vm.store.live(), 1);
        assert_eq!(vm.backend.table_count(), 1);
        assert_eq!(vm.mapping_count(), 0);
    }
    #[test]
    fn maps_multiple_pages_and_rolls_back_partial_range() {
        let mut vm = new_vm();
        vm.map_contiguous_borrowed(0x20_000, 0x40_000, 3, rw())
            .unwrap();
        assert_eq!(vm.mapping_count(), 3);
        assert_eq!(vm.translate(0x22_123).unwrap().physical, 0x42_123);
        for v in [0x20_000, 0x21_000, 0x22_000] {
            vm.unmap_4k(v).unwrap();
        }
        assert_eq!(vm.mapping_count(), 0);
        let mut small: PageTableVm<MockFrames<16>, MockBackend<16>, MockTlb, 8, 1> =
            PageTableVm::new(
                MockFrames::new(0x30_0000),
                MockBackend::new(),
                MockTlb::new(),
                CFG,
            )
            .unwrap();
        assert_eq!(
            small.map_contiguous_borrowed(0x20_000, 0x40_000, 2, rw()),
            Err(VmError::Capacity)
        );
        assert_eq!(small.mapping_count(), 0);
    }
    #[test]
    fn inherited_parent_write_restriction_is_effective() {
        let mut vm = new_vm();
        vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed)
            .unwrap();
        let ix =
            crate::e3::vm::geometry::indices(crate::e3::vm::geometry::PageMode::FourLevel, 0x4000)
                .unwrap();
        let raw = vm.backend.read_entry(vm.root_physical(), ix.pml4).unwrap();
        vm.backend
            .corrupt(vm.root_physical(), ix.pml4, raw & !2)
            .unwrap();
        assert!(!vm.translate(0x4000).unwrap().permissions.write);
    }
    #[test]
    fn malformed_root_entry_is_detected_by_audit() {
        let mut vm = new_vm();
        vm.backend
            .corrupt(vm.root_physical(), 0, 1 | (1 << 52))
            .unwrap();
        assert_eq!(vm.audit(), Err(VmError::Malformed));
    }
    #[test]
    fn invalidation_is_recorded_after_mapping_and_unmapping() {
        let mut vm = new_vm();
        vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed)
            .unwrap();
        assert_eq!(vm.tlb.events[0], 0x4000);
        vm.unmap_4k(0x4000).unwrap();
        assert_eq!(vm.tlb.events[1], 0x4000);
    }
    #[test]
    fn failed_unmap_restores_the_original_mapping() {
        let mut vm = new_vm();
        vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed)
            .unwrap();
        vm.tlb.fail = true;
        assert_eq!(vm.unmap_4k(0x4000), Err(VmError::TlbUncertain));
        assert_eq!(vm.translate(0x4000).unwrap().physical, 0x9000);
        assert_eq!(vm.mapping_count(), 1);
        vm.tlb.fail = false;
        vm.unmap_4k(0x4000).unwrap();
    }
    #[test]
    fn teardown_requires_all_caller_owned_frames_returned() {
        let mut vm = new_vm();
        let frame = vm.allocate_frame().unwrap();
        assert_eq!(vm.teardown(), Err(VmError::FramesRemain));
        vm.release_frame(frame).unwrap();
        vm.teardown().unwrap();
    }
    #[test]
    fn teardown_tlb_failure_keeps_root_owned_for_retry() {
        let mut vm = new_vm();
        vm.tlb.fail = true;
        assert_eq!(vm.teardown(), Err(VmError::TlbUncertain));
        assert_eq!(vm.store.live(), 1);
        vm.tlb.fail = false;
        vm.teardown().unwrap();
    }
    #[test]
    fn teardown_is_one_shot_and_refuses_live_mappings() {
        let mut vm = new_vm();
        vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed)
            .unwrap();
        assert_eq!(vm.teardown(), Err(VmError::MappingsRemain));
        vm.unmap_4k(0x4000).unwrap();
        vm.teardown().unwrap();
        assert_eq!(vm.teardown(), Err(VmError::AlreadyTornDown));
    }
    #[test]
    fn kernel_mapping_is_confined_to_kernel_half() {
        let mut vm = new_vm();
        let p = Perms {
            read: true,
            write: true,
            execute: false,
            user: false,
        };
        let va = 0xffff_8000_0000_4000;
        vm.map_4k(va, 0x9000, p, MapOwnership::Borrowed).unwrap();
        assert!(!vm.translate(va).unwrap().permissions.user);
        assert_eq!(
            vm.map_4k(0x4000, 0xa000, p, MapOwnership::Borrowed),
            Err(VmError::OutsideLayout)
        );
    }
    #[test]
    fn partial_contiguous_map_failure_preserves_preexisting_page() {
        let mut vm = new_vm();
        vm.map_4k(0x21_000, 0x51_000, rw(), MapOwnership::Borrowed)
            .unwrap();
        assert_eq!(
            vm.map_contiguous_borrowed(0x20_000, 0x40_000, 2, rw()),
            Err(VmError::Overlap)
        );
        assert_eq!(vm.mapping_count(), 1);
        assert_eq!(vm.translate(0x20_000), Err(VmError::NotMapped));
        assert_eq!(vm.translate(0x21_000).unwrap().physical, 0x51_000);
    }
    #[test]
    fn reclaimed_table_frames_can_be_reused() {
        let mut vm: PageTableVm<MockFrames<8>, MockBackend<8>, MockTlb, 4, 4> = PageTableVm::new(
            MockFrames::new(0x50_0000),
            MockBackend::new(),
            MockTlb::new(),
            CFG,
        )
        .unwrap();
        vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed)
            .unwrap();
        vm.unmap_4k(0x4000).unwrap();
        assert_eq!(vm.store.live(), 1);
        vm.map_4k(0x5000, 0xa000, rw(), MapOwnership::Borrowed)
            .unwrap();
        assert_eq!(vm.translate(0x5000).unwrap().physical, 0xa000);
    }
    #[test]
    fn invalid_configuration_returns_all_constructor_resources() {
        let mut error = PageTableVm::<MockFrames<4>, MockBackend<4>, MockTlb, 4, 4>::new(
            MockFrames::new(0x1000),
            MockBackend::new(),
            MockTlb::new(),
            VmConfig::new(true, 64),
        )
        .err()
        .unwrap();

        assert_eq!(error.kind(), VmError::UnsupportedFeature);
        assert_eq!(error.store_error(), None);
        assert_eq!(error.live_table_count(), 0);
        assert_eq!(error.retry_cleanup(), Ok(()));
    }

    #[test]
    fn failed_root_initialization_preserves_pending_cleanup_for_retry() {
        let mut frames = MockFrames::<4>::new(0x1000);
        frames.fail_next_releases(1);

        let mut error = PageTableVm::<MockFrames<4>, MockBackend<0>, MockTlb, 4, 4>::new(
            frames,
            MockBackend::new(),
            MockTlb::new(),
            CFG,
        )
        .err()
        .unwrap();

        assert_eq!(error.kind(), VmError::Frame);
        assert_eq!(error.store_error(), Some(StoreError::CleanupPending));
        assert_eq!(error.pending_cleanup_count(), 1);
        assert_eq!(error.live_table_count(), 0);

        assert_eq!(error.retry_cleanup(), Ok(()));
        assert_eq!(error.pending_cleanup_count(), 0);
        assert_eq!(error.live_table_count(), 0);
    }

    #[test]
    fn invalid_root_address_preserves_live_root_when_release_fails() {
        let mut frames = MockFrames::<4>::new(0x1_0000_0000);
        frames.fail_next_releases(1);

        let mut error = PageTableVm::<MockFrames<4>, MockBackend<4>, MockTlb, 4, 4>::new(
            frames,
            MockBackend::new(),
            MockTlb::new(),
            VmConfig::new(true, 32),
        )
        .err()
        .unwrap();

        assert_eq!(error.kind(), VmError::PhysicalAddress);
        assert_eq!(error.live_table_count(), 1);
        assert_eq!(error.pending_cleanup_count(), 0);

        assert_eq!(error.retry_cleanup(), Ok(()));
        assert_eq!(error.live_table_count(), 0);
    }

    #[test]
    fn configuration_rejects_unsupported_width_and_missing_nx() {
        assert!(matches!(
            PageTableVm::<MockFrames<4>, MockBackend<4>, MockTlb, 4, 4>::new(
                MockFrames::new(0x1000),
                MockBackend::new(),
                MockTlb::new(),
                VmConfig::new(true, 64)
            ),
            Err(error) if error.kind() == VmError::UnsupportedFeature
        ));
        assert!(matches!(
            PageTableVm::<MockFrames<4>, MockBackend<4>, MockTlb, 4, 4>::new(
                MockFrames::new(0x1_0000_0000),
                MockBackend::new(),
                MockTlb::new(),
                VmConfig::new(true, 32)
            ),
            Err(error) if error.kind() == VmError::PhysicalAddress
        ));
        let mut vm: PageTableVm<MockFrames<8>, MockBackend<8>, MockTlb, 8, 4> = PageTableVm::new(
            MockFrames::new(0x1000),
            MockBackend::new(),
            MockTlb::new(),
            VmConfig::new(false, 36),
        )
        .unwrap();
        assert_eq!(
            vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed),
            Err(VmError::UnsupportedFeature)
        );
        let executable = Perms {
            read: true,
            write: false,
            execute: true,
            user: true,
        };
        assert!(
            vm.map_4k(0x4000, 0x9000, executable, MapOwnership::Borrowed)
                .is_ok()
        );
    }
    #[test]
    fn invalid_address_and_duplicate_mapping_are_rejected() {
        let mut vm = new_vm();
        assert_eq!(
            vm.map_4k(0x0000_8000_0000_0000, 0x9000, rw(), MapOwnership::Borrowed),
            Err(VmError::NonCanonical)
        );
        vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed)
            .unwrap();
        assert_eq!(
            vm.map_4k(0x4000, 0xa000, rw(), MapOwnership::Borrowed),
            Err(VmError::Overlap)
        );
    }
    #[test]
    fn tlb_failure_rolls_back_new_mapping() {
        let mut vm = new_vm();
        vm.tlb.fail = true;
        assert_eq!(
            vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed),
            Err(VmError::TlbUncertain)
        );
        assert_eq!(vm.mapping_count(), 0);
    }
    fn synthetic_kernel_template() -> KernelRootTemplate {
        let mut kernel_half = [0u64; 256];
        for slot in [272usize, 286, 511] {
            kernel_half[slot - 256] = (0x20_0000 + (slot as u64) * 4096) | 0b11;
        }
        KernelRootTemplate {
            source_root: 0x80_0000,
            identity_entry: 0x11_0000 | 0b11,
            kernel_half,
        }
    }

    #[test]
    fn shared_kernel_template_is_audited_but_never_owned_or_released() {
        let mut vm = new_vm();
        let template = synthetic_kernel_template();
        vm.install_kernel_template(&template).unwrap();
        assert_eq!(vm.kernel_template_source(), Some(template.source_root()));
        let report = vm.audit().unwrap();
        assert_eq!(report.shared_root_entries, 4);
        assert_eq!(vm.store.live(), 1);

        let user = Perms {
            read: true,
            write: true,
            execute: false,
            user: true,
        };
        let va = 0x0000_0080_0000_1000;
        vm.map_4k(va, 0x90_0000, user, MapOwnership::Borrowed)
            .unwrap();
        assert_eq!(
            vm.map_4k(0x4000, 0x91_0000, user, MapOwnership::Borrowed),
            Err(VmError::KernelTemplate)
        );
        assert_eq!(vm.audit().unwrap().shared_root_entries, 4);
        vm.unmap_4k(va).unwrap();
        vm.teardown().unwrap();
    }

    #[test]
    fn kernel_template_is_single_install_and_requires_an_empty_vm() {
        let mut vm = new_vm();
        let template = synthetic_kernel_template();
        vm.install_kernel_template(&template).unwrap();
        assert_eq!(
            vm.install_kernel_template(&template),
            Err(VmError::KernelTemplate)
        );

        let mut other = new_vm();
        other
            .map_4k(0x4000, 0x90_0000, rw(), MapOwnership::Borrowed)
            .unwrap();
        assert_eq!(
            other.install_kernel_template(&template),
            Err(VmError::KernelTemplate)
        );
        other.unmap_4k(0x4000).unwrap();
        other.teardown().unwrap();
    }

    #[test]
    fn teardown_refuses_a_root_marked_loaded() {
        let mut vm = new_vm();
        vm.mark_root_loaded().unwrap();
        assert_eq!(vm.teardown(), Err(VmError::RootActive));
    }
}
