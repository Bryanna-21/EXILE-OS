//! Ownership-tracked physical pages for Intel VT-d translation structures.
//!
//! This pool allocates, validates, zeroes and accesses physical table pages. It does
//! not program a DRHD or enable translation.
use crate::e3::vm::{
    backend::{BackendError, PageTableMemory},
    frame_source::{FrameLease, FrameSource, FrameSourceError},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VtdTablePoolError {
    Capacity,
    InvalidAddressWidth,
    AddressOutOfRange,
    Frame(FrameSourceError),
    Backend(BackendError),
    StaleHandle,
    GenerationExhausted,
}
impl From<FrameSourceError> for VtdTablePoolError {
    fn from(value: FrameSourceError) -> Self {
        Self::Frame(value)
    }
}
impl From<BackendError> for VtdTablePoolError {
    fn from(value: BackendError) -> Self {
        Self::Backend(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VtdTablePage {
    slot: u16,
    generation: u32,
    physical: u64,
}
impl VtdTablePage {
    pub const fn physical(self) -> u64 {
        self.physical
    }
}

struct Slot {
    lease: Option<FrameLease>,
    generation: u32,
    registered: bool,
    retired: bool,
}

/// Bounded owner of physical table pages.
pub struct VtdTablePool<F, B, const N: usize> {
    frames: F,
    memory: B,
    slots: [Slot; N],
    address_width: u8,
}
impl<F: FrameSource, B: PageTableMemory, const N: usize> VtdTablePool<F, B, N> {
    pub fn new(frames: F, memory: B, address_width: u8) -> Result<Self, VtdTablePoolError> {
        if !(32..=52).contains(&address_width) {
            return Err(VtdTablePoolError::InvalidAddressWidth);
        }
        if N > u16::MAX as usize + 1 {
            return Err(VtdTablePoolError::Capacity);
        }
        Ok(Self {
            frames,
            memory,
            slots: core::array::from_fn(|_| Slot {
                lease: None,
                generation: 1,
                registered: false,
                retired: false,
            }),
            address_width,
        })
    }
    pub fn live_pages(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.lease.is_some())
            .count()
    }
    pub const fn address_width(&self) -> u8 {
        self.address_width
    }
    pub fn allocate_zeroed(&mut self) -> Result<VtdTablePage, VtdTablePoolError> {
        let index = self
            .slots
            .iter()
            .position(|slot| slot.lease.is_none() && !slot.retired)
            .ok_or(VtdTablePoolError::Capacity)?;
        let lease = self.frames.allocate()?;
        let physical = lease.physical();
        if !self.frames.validate(lease) {
            return Err(VtdTablePoolError::Frame(FrameSourceError::Stale));
        }
        // Record ownership before address validation or backend initialization so
        // every later failure has a retryable cleanup path.
        let generation = self.slots[index].generation;
        self.slots[index].lease = Some(lease);
        self.slots[index].registered = false;
        let page = VtdTablePage {
            slot: index as u16,
            generation,
            physical,
        };
        let limit = 1u64 << self.address_width;
        if physical == 0 || physical & 0xfff != 0 || physical >= limit {
            return match self.release(page) {
                Ok(()) => Err(VtdTablePoolError::AddressOutOfRange),
                Err(error) => Err(error),
            };
        }
        if let Err(error) = self.memory.zero_table_owned(physical, lease) {
            return match self.release(page) {
                Ok(()) => Err(VtdTablePoolError::Backend(error)),
                Err(cleanup) => Err(cleanup),
            };
        }
        self.slots[index].registered = true;
        Ok(page)
    }
    fn validate_owned_page(&self, page: VtdTablePage) -> Result<FrameLease, VtdTablePoolError> {
        let slot = self
            .slots
            .get(page.slot as usize)
            .ok_or(VtdTablePoolError::StaleHandle)?;
        let lease = slot.lease.ok_or(VtdTablePoolError::StaleHandle)?;
        if slot.generation != page.generation
            || lease.physical() != page.physical
            || !self.frames.validate(lease)
        {
            return Err(VtdTablePoolError::StaleHandle);
        }
        Ok(lease)
    }
    fn validate_page(&self, page: VtdTablePage) -> Result<FrameLease, VtdTablePoolError> {
        let lease = self.validate_owned_page(page)?;
        if !self.slots[page.slot as usize].registered {
            return Err(VtdTablePoolError::StaleHandle);
        }
        Ok(lease)
    }
    pub fn read_entry(&self, page: VtdTablePage, index: usize) -> Result<u64, VtdTablePoolError> {
        self.validate_page(page)?;
        Ok(self.memory.read_entry(page.physical, index)?)
    }
    pub fn write_entry(
        &mut self,
        page: VtdTablePage,
        index: usize,
        value: u64,
    ) -> Result<(), VtdTablePoolError> {
        self.validate_page(page)?;
        self.memory.write_entry(page.physical, index, value)?;
        Ok(())
    }
    /// Unregisters the CPU access path before returning the physical frame.
    /// Failed releases remain tracked and can be retried.
    pub fn release(&mut self, page: VtdTablePage) -> Result<(), VtdTablePoolError> {
        let index = page.slot as usize;
        let lease = self.validate_owned_page(page)?;
        if self.slots[index].registered {
            self.memory.release_table_checked(page.physical)?;
            self.slots[index].registered = false;
        }
        self.frames.release(lease)?;
        let slot = &mut self.slots[index];
        slot.lease = None;
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
        } else {
            slot.retired = true;
        }
        Ok(())
    }
    /// Returns the current generation-checked handle for a live physical page.
    pub fn page_for_physical(&self, physical: u64) -> Option<VtdTablePage> {
        self.slots.iter().enumerate().find_map(|(index, slot)| {
            let lease = slot.lease?;
            (slot.registered && lease.physical() == physical).then_some(VtdTablePage {
                slot: index as u16,
                generation: slot.generation,
                physical,
            })
        })
    }
    /// Releases every live page in reverse allocation-slot order. Failures remain
    /// tracked and all remaining pages are still attempted.
    pub fn release_all(&mut self) -> Result<(), VtdTablePoolError> {
        let mut first = Ok(());
        for index in (0..N).rev() {
            if let Some(lease) = self.slots[index].lease {
                let page = VtdTablePage {
                    slot: index as u16,
                    generation: self.slots[index].generation,
                    physical: lease.physical(),
                };
                if let Err(error) = self.release(page) {
                    if first.is_ok() {
                        first = Err(error);
                    }
                }
            }
        }
        first
    }
    pub fn into_parts(self) -> (F, B) {
        (self.frames, self.memory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e3::vm::{backend::MockBackend, frame_source::MockFrames};

    #[test]
    fn allocates_zeroes_accesses_and_releases_owned_pages() {
        let frames = MockFrames::<4>::new(0x20_0000);
        let memory = MockBackend::<4>::new();
        let mut pool = VtdTablePool::<_, _, 4>::new(frames, memory, 48).unwrap();
        let page = pool.allocate_zeroed().unwrap();
        assert_eq!(page.physical(), 0x20_0000);
        assert_eq!(pool.live_pages(), 1);
        assert_eq!(pool.read_entry(page, 0), Ok(0));
        pool.write_entry(page, 17, 0x1234_5003).unwrap();
        assert_eq!(pool.read_entry(page, 17), Ok(0x1234_5003));
        pool.release(page).unwrap();
        assert_eq!(pool.live_pages(), 0);
        assert_eq!(
            pool.read_entry(page, 17),
            Err(VtdTablePoolError::StaleHandle)
        );
        let (frames, memory) = pool.into_parts();
        assert_eq!(frames.live(), 0);
        assert_eq!(memory.table_count(), 0);
    }

    #[test]
    fn failed_zeroing_returns_frame_to_source() {
        let frames = MockFrames::<2>::new(0x30_0000);
        let mut memory = MockBackend::<2>::new();
        memory.fail_zeroes(0, 1);
        let mut pool = VtdTablePool::<_, _, 2>::new(frames, memory, 48).unwrap();
        assert!(matches!(
            pool.allocate_zeroed(),
            Err(VtdTablePoolError::Backend(BackendError::InjectedFailure))
        ));
        assert_eq!(pool.live_pages(), 0);
        let (frames, memory) = pool.into_parts();
        assert_eq!(frames.live(), 0);
        assert_eq!(memory.table_count(), 0);
    }

    #[test]
    fn rejects_frames_outside_address_width() {
        let frames = MockFrames::<2>::new(1u64 << 40);
        let memory = MockBackend::<2>::new();
        let mut pool = VtdTablePool::<_, _, 2>::new(frames, memory, 39).unwrap();
        assert_eq!(
            pool.allocate_zeroed(),
            Err(VtdTablePoolError::AddressOutOfRange)
        );
        let (frames, memory) = pool.into_parts();
        assert_eq!(frames.live(), 0);
        assert_eq!(memory.table_count(), 0);
    }

    #[test]
    fn rejects_invalid_width_and_enforces_capacity() {
        let frames = MockFrames::<2>::new(0x40_0000);
        let memory = MockBackend::<2>::new();
        assert!(matches!(
            VtdTablePool::<_, _, 2>::new(frames, memory, 31),
            Err(VtdTablePoolError::InvalidAddressWidth)
        ));
        let frames = MockFrames::<2>::new(0x40_0000);
        let memory = MockBackend::<2>::new();
        let mut pool = VtdTablePool::<_, _, 1>::new(frames, memory, 48).unwrap();
        let page = pool.allocate_zeroed().unwrap();
        assert_eq!(pool.allocate_zeroed(), Err(VtdTablePoolError::Capacity));
        pool.release(page).unwrap();
    }
}

/// Errors from building and walking a physical four-level VT-d second-level tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VtdSecondLevelError {
    InvalidAddressWidth,
    InvalidIova,
    InvalidPhysicalAddress,
    InvalidPermissions,
    AlreadyMapped,
    NotMapped,
    PermissionDenied,
    MalformedEntry,
    Backend(VtdTablePoolError),
}
impl From<VtdTablePoolError> for VtdSecondLevelError {
    fn from(value: VtdTablePoolError) -> Self {
        Self::Backend(value)
    }
}

/// Physical four-level second-level paging hierarchy.
///
/// The tree is constructed through owned, zeroed physical pages. It deliberately
/// exposes no translation-enable operation: callers must finish requester
/// isolation, RMRR identity mappings, and IOTLB invalidation before programming a
/// DRHD. A tree may be torn down only while hardware is not walking it.
pub struct VtdSecondLevelTree<F, B, const N: usize> {
    pool: VtdTablePool<F, B, N>,
    root: VtdTablePage,
    address_width: u8,
    torn_down: bool,
}
impl<F: FrameSource, B: PageTableMemory, const N: usize> VtdSecondLevelTree<F, B, N> {
    /// Allocates the level-four root. On failure the caller receives the pool back.
    pub fn new(
        mut pool: VtdTablePool<F, B, N>,
        address_width: u8,
    ) -> Result<Self, (VtdSecondLevelError, VtdTablePool<F, B, N>)> {
        if !(32..=48).contains(&address_width) {
            return Err((VtdSecondLevelError::InvalidAddressWidth, pool));
        }
        let root = match pool.allocate_zeroed() {
            Ok(page) => page,
            Err(error) => return Err((VtdSecondLevelError::Backend(error), pool)),
        };
        Ok(Self {
            pool,
            root,
            address_width,
            torn_down: false,
        })
    }
    pub const fn root_physical(&self) -> u64 {
        self.root.physical()
    }
    pub fn live_pages(&self) -> usize {
        self.pool.live_pages()
    }
    fn check_iova(&self, iova: u64) -> Result<(), VtdSecondLevelError> {
        if iova & 0xfff != 0 || iova >= (1u64 << self.address_width) {
            return Err(VtdSecondLevelError::InvalidIova);
        }
        if self.torn_down {
            return Err(VtdSecondLevelError::Backend(VtdTablePoolError::StaleHandle));
        }
        Ok(())
    }
    fn indices(iova: u64) -> [usize; 4] {
        [
            ((iova >> 39) & 0x1ff) as usize,
            ((iova >> 30) & 0x1ff) as usize,
            ((iova >> 21) & 0x1ff) as usize,
            ((iova >> 12) & 0x1ff) as usize,
        ]
    }
    fn child_page(&self, entry: u64) -> Result<VtdTablePage, VtdSecondLevelError> {
        if entry & 0b11 != 0b11 || entry & (1 << 7) != 0 {
            return Err(VtdSecondLevelError::MalformedEntry);
        }
        let physical = entry & 0x000f_ffff_ffff_f000;
        self.pool
            .page_for_physical(physical)
            .ok_or(VtdSecondLevelError::MalformedEntry)
    }
    /// Maps one 4 KiB IOVA. Intermediate links are read/write; leaf permissions
    /// are the exact device permissions requested by the caller.
    pub fn map_4k(
        &mut self,
        iova: u64,
        physical: u64,
        permissions: super::vtd::VtdPagePermissions,
    ) -> Result<(), VtdSecondLevelError> {
        self.check_iova(iova)?;
        if physical == 0 || physical & 0xfff != 0 || physical >= (1u64 << self.pool.address_width())
        {
            return Err(VtdSecondLevelError::InvalidPhysicalAddress);
        }
        if !permissions.read && !permissions.write {
            return Err(VtdSecondLevelError::InvalidPermissions);
        }
        let leaf_bits = u64::from(permissions.read) | (u64::from(permissions.write) << 1);
        let indexes = Self::indices(iova);
        let mut parent = self.root;
        for index in indexes[..3].iter().copied() {
            let raw = self.pool.read_entry(parent, index)?;
            if raw & 1 != 0 {
                parent = self.child_page(raw)?;
                continue;
            }
            let child = self.pool.allocate_zeroed()?;
            let link = child.physical() | 0b11;
            if let Err(error) = self.pool.write_entry(parent, index, link) {
                // A failed backend write is contractually unchanged. If release
                // fails, the pool retains the orphan for release_all().
                let _ = self.pool.release(child);
                return Err(VtdSecondLevelError::Backend(error));
            }
            if self.pool.read_entry(parent, index)? != link {
                // Keep the child owned: hardware reachability is uncertain.
                return Err(VtdSecondLevelError::MalformedEntry);
            }
            parent = child;
        }
        let leaf_index = indexes[3];
        if self.pool.read_entry(parent, leaf_index)? & 0b11 != 0 {
            return Err(VtdSecondLevelError::AlreadyMapped);
        }
        let leaf = physical | leaf_bits;
        self.pool.write_entry(parent, leaf_index, leaf)?;
        if self.pool.read_entry(parent, leaf_index)? != leaf {
            return Err(VtdSecondLevelError::MalformedEntry);
        }
        Ok(())
    }
    /// Removes a 4 KiB leaf. Empty intermediate pages are retained until teardown,
    /// avoiding unsafe reclamation while the IOMMU may still cache walk state.
    pub fn unmap_4k(&mut self, iova: u64) -> Result<u64, VtdSecondLevelError> {
        self.check_iova(iova)?;
        let indexes = Self::indices(iova);
        let mut parent = self.root;
        for index in indexes[..3].iter().copied() {
            let raw = self.pool.read_entry(parent, index)?;
            parent = self.child_page(raw)?;
        }
        let index = indexes[3];
        let raw = self.pool.read_entry(parent, index)?;
        if raw & 0b11 == 0 {
            return Err(VtdSecondLevelError::NotMapped);
        }
        self.pool.write_entry(parent, index, 0)?;
        if self.pool.read_entry(parent, index)? != 0 {
            return Err(VtdSecondLevelError::MalformedEntry);
        }
        Ok(raw & 0x000f_ffff_ffff_f000)
    }
    /// Resolves an IOVA and enforces read/write permissions at the leaf.
    pub fn translate(&self, iova: u64, write: bool) -> Result<u64, VtdSecondLevelError> {
        if iova >= (1u64 << self.address_width) {
            return Err(VtdSecondLevelError::InvalidIova);
        }
        if self.torn_down {
            return Err(VtdSecondLevelError::Backend(VtdTablePoolError::StaleHandle));
        }
        let indexes = Self::indices(iova);
        let mut parent = self.root;
        for index in indexes[..3].iter().copied() {
            let raw = self.pool.read_entry(parent, index)?;
            parent = self.child_page(raw)?;
        }
        let leaf = self.pool.read_entry(parent, indexes[3])?;
        let required_permission = if write { 2 } else { 1 };
        if leaf & required_permission == 0 {
            return Err(if leaf & 0b11 == 0 {
                VtdSecondLevelError::NotMapped
            } else {
                VtdSecondLevelError::PermissionDenied
            });
        }
        Ok((leaf & 0x000f_ffff_ffff_f000) | (iova & 0xfff))
    }
    /// Installs firmware-reserved memory as identity-mapped, read/write pages.
    ///
    /// RMRR ranges are already requester-scoped and page-aligned by DMAR parsing.
    /// Mapping them identity-preserves device firmware buffers while keeping the
    /// mapping restricted to the exact ranges assigned to this requester.
    pub fn map_requester_rmrr_identity(
        &mut self,
        mappings: &super::vtd::RequesterRmrrSet,
    ) -> Result<usize, VtdSecondLevelError> {
        let mut mapped_pages = 0usize;
        for mapping in mappings.iter() {
            if mapping.length == 0
                || mapping.physical_start & 0xfff != 0
                || mapping.length & 0xfff != 0
            {
                return Err(VtdSecondLevelError::InvalidPhysicalAddress);
            }
            let end = mapping
                .physical_start
                .checked_add(mapping.length)
                .ok_or(VtdSecondLevelError::InvalidPhysicalAddress)?;
            let mut physical = mapping.physical_start;
            while physical < end {
                self.map_4k(
                    physical,
                    physical,
                    super::vtd::VtdPagePermissions::READ_WRITE,
                )?;
                mapped_pages = mapped_pages
                    .checked_add(1)
                    .ok_or(VtdSecondLevelError::InvalidPhysicalAddress)?;
                physical = physical
                    .checked_add(4096)
                    .ok_or(VtdSecondLevelError::InvalidPhysicalAddress)?;
            }
        }
        Ok(mapped_pages)
    }

    /// Releases all physical table pages. The caller must first prove that no DRHD
    /// is using this root and that required invalidation has completed.
    pub fn teardown(&mut self) -> Result<(), VtdSecondLevelError> {
        if self.torn_down {
            return Err(VtdSecondLevelError::Backend(VtdTablePoolError::StaleHandle));
        }
        self.pool.release_all()?;
        self.torn_down = true;
        Ok(())
    }
}

#[cfg(test)]
mod physical_tree_tests {
    use super::*;
    use crate::e3::vm::{backend::MockBackend, frame_source::MockFrames};

    fn tree<const FRAMES: usize, const TABLES: usize>(
        base: u64,
    ) -> VtdSecondLevelTree<MockFrames<FRAMES>, MockBackend<TABLES>, TABLES> {
        let frames = MockFrames::<FRAMES>::new(base);
        let memory = MockBackend::<TABLES>::new();
        let pool = VtdTablePool::<_, _, TABLES>::new(frames, memory, 48).unwrap();
        VtdSecondLevelTree::new(pool, 48).unwrap()
    }

    #[test]
    fn builds_walks_maps_and_unmaps_a_real_four_level_table_tree() {
        let mut tree = tree::<8, 8>(0x80_0000);
        let root = tree.root_physical();
        tree.map_4k(
            0x1234_5000,
            0x90_0000,
            super::super::vtd::VtdPagePermissions::READ_WRITE,
        )
        .unwrap();
        assert_eq!(tree.live_pages(), 4); // root plus three intermediate levels
        assert_eq!(tree.translate(0x1234_5678, false), Ok(0x90_0678));
        assert_eq!(tree.translate(0x1234_5678, true), Ok(0x90_0678));
        assert_eq!(tree.unmap_4k(0x1234_5000), Ok(0x90_0000));
        assert_eq!(
            tree.translate(0x1234_5678, false),
            Err(VtdSecondLevelError::NotMapped)
        );
        assert_eq!(tree.root_physical(), root);
        tree.teardown().unwrap();
        assert_eq!(tree.live_pages(), 0);
    }

    #[test]
    fn shares_intermediate_tables_and_enforces_leaf_permissions() {
        let mut tree = tree::<8, 8>(0xa0_0000);
        tree.map_4k(
            0x4000,
            0xb0_0000,
            super::super::vtd::VtdPagePermissions::READ_ONLY,
        )
        .unwrap();
        tree.map_4k(
            0x5000,
            0xb0_1000,
            super::super::vtd::VtdPagePermissions::READ_WRITE,
        )
        .unwrap();
        assert_eq!(tree.live_pages(), 4);
        assert_eq!(
            tree.translate(0x4001, true),
            Err(VtdSecondLevelError::PermissionDenied)
        );
        assert_eq!(tree.translate(0x4001, false), Ok(0xb0_0001));
        assert_eq!(tree.translate(0x5001, true), Ok(0xb0_1001));
        tree.teardown().unwrap();
    }

    #[test]
    fn allocation_failure_leaves_every_allocated_page_owned_and_reclaimable() {
        let mut tree = tree::<2, 2>(0xc0_0000);
        assert!(matches!(
            tree.map_4k(
                0x1000,
                0xd0_0000,
                super::super::vtd::VtdPagePermissions::READ_WRITE
            ),
            Err(VtdSecondLevelError::Backend(VtdTablePoolError::Capacity))
        ));
        assert_eq!(tree.live_pages(), 2);
        tree.teardown().unwrap();
        assert_eq!(tree.live_pages(), 0);
    }

    #[test]
    fn rejects_duplicate_and_out_of_width_mappings() {
        let mut tree = tree::<8, 8>(0xe0_0000);
        tree.map_4k(
            0x2000,
            0xf0_0000,
            super::super::vtd::VtdPagePermissions::READ_WRITE,
        )
        .unwrap();
        assert_eq!(
            tree.map_4k(
                0x2000,
                0xf0_1000,
                super::super::vtd::VtdPagePermissions::READ_WRITE
            ),
            Err(VtdSecondLevelError::AlreadyMapped)
        );
        assert_eq!(
            tree.map_4k(
                1u64 << 48,
                0xf0_2000,
                super::super::vtd::VtdPagePermissions::READ_WRITE
            ),
            Err(VtdSecondLevelError::InvalidIova)
        );
        tree.teardown().unwrap();
    }
}
