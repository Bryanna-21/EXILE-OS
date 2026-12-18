//! Live kernel stack mapping service (U3). See `mod.rs` for scope and reuse.
//!
//! Slot layout (from `kstack::StackPool`): `[guard: 4 KiB, never mapped][stack pages]`.
//! `create` order:   slot -> H2 lease -> journalled PTEs -> verify -> commit.
//!                   Ordinary failures roll back; rollback or cleanup failures retain ownership
//!                   in a pending or quarantined slot rather than freeing uncertain resources.
//! `destroy` order:  journalled unmap -> `invlpg` per page -> release lease -> free slot.
//! Frames are never released before the stale translation is gone; if a step after the unmap
//! fails the slot stays reserved as pending and `reclaim` finishes it.
use super::Error;
use super::geometry::Geometry;
use super::pt::{is_kernel_data_page, is_unmapped, unmap_page};
use crate::d5_address_space::PhysMem;
use crate::e3::vm::tlb::TlbInvalidator;
use crate::h2::{AllocationConstraints, FrameOwner, H2FrameHandle};
use crate::kstack::{MAX_SLOTS, PAGE, Stack, StackPool};
use crate::u2::boot_adapter::KernelFrames;
use crate::u2::mapping_apply::map_page;
use crate::u2::mapping_plan::PERMS_DATA;
use crate::u2::mapping_transaction::with_txn;
use crate::u2::table_allocator::TableFrames;

/// Page-table frames this service may hold: one PD and one PT, plus headroom for rollback.
const TABLES: usize = 8;
/// Journal entries per transaction (one per PTE of the largest stack).
const JOURNAL: usize = 64;

static NEXT_INSTANCE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);

enum Slot {
    Free,
    Active {
        lease: H2FrameHandle,
    },
    /// Unmapped; cleanup can be retried. None means H2 already released the lease.
    Pending {
        lease: Option<H2FrameHandle>,
        token: Stack,
        flushed: bool,
    },
    /// Page-table rollback failed; mapping state is unknown. Never reclaim automatically.
    Quarantined {
        lease: H2FrameHandle,
        token: Stack,
    },
}

/// Ownership token for one mapped stack. Neither `Copy` nor `Clone`.
#[derive(Debug)]
pub struct VmStack {
    token: Option<Stack>,
    instance: u64,
    slot: usize,
    base: u64,
    top: u64,
    guard: u64,
}

impl VmStack {
    pub fn base(&self) -> u64 {
        self.base
    }
    /// Initial stack pointer (16-byte aligned, exclusive end of the stack).
    pub fn top(&self) -> u64 {
        self.top
    }
    /// First address of the one-page guard directly below `base`.
    pub fn guard_base(&self) -> u64 {
        self.guard
    }
    pub fn slot(&self) -> usize {
        self.slot
    }
    pub fn is_active(&self) -> bool {
        self.token.is_some()
    }
}

pub struct StackVm<
    'k,
    'a,
    'h,
    M: PhysMem,
    L: TlbInvalidator,
    const R: usize,
    const A: usize,
    const N: usize,
> {
    mem: M,
    tlb: L,
    root: u64,
    geometry: Geometry,
    pool: StackPool,
    tables: TableFrames<&'k mut KernelFrames<'a, 'h, R, A, N>, TABLES>,
    slots: [Slot; MAX_SLOTS],
    instance: u64,
    phys_limit: u64,
}

impl<'k, 'a, 'h, M: PhysMem, L: TlbInvalidator, const R: usize, const A: usize, const N: usize>
    StackVm<'k, 'a, 'h, M, L, R, A, N>
{
    /// `root` is the active kernel PML4; `phys_limit` is the exclusive physical ceiling for stack
    /// frames (the direct-map limit), so every frame stays reachable through the direct map.
    pub fn new(
        mem: M,
        tlb: L,
        root: u64,
        geometry: Geometry,
        frames: &'k mut KernelFrames<'a, 'h, R, A, N>,
        phys_limit: u64,
    ) -> Result<Self, Error> {
        let span = geometry.span();
        let pool = StackPool::new(
            geometry.base(),
            span,
            geometry.stack_bytes(),
            geometry.base() + span,
        )
        .map_err(|_| Error::Geometry)?;
        if pool.capacity() != geometry.slots() || root == 0 || root & 0xfff != 0 {
            return Err(Error::Geometry);
        }
        let mut vm = Self {
            mem,
            tlb,
            root,
            geometry,
            pool,
            tables: TableFrames::new(frames),
            slots: core::array::from_fn(|_| Slot::Free),
            instance: 0,
            phys_limit,
        };

        // Reject an occupied window before consuming a unique instance identifier.
        vm.require_window_empty()?;

        // Never wrap and reuse an identity belonging to an earlier StackVm.
        let mut current = NEXT_INSTANCE.load(core::sync::atomic::Ordering::Relaxed);
        let instance = loop {
            let Some(updated) = current.checked_add(1) else {
                return Err(Error::InstanceExhausted);
            };
            match NEXT_INSTANCE.compare_exchange(
                current,
                updated,
                core::sync::atomic::Ordering::Relaxed,
                core::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(old) => break old,
                Err(actual) => current = actual,
            }
        };

        vm.instance = instance;
        Ok(vm)
    }

    fn require_window_empty(&self) -> Result<(), Error> {
        let mut va = self.geometry.base();
        let end = va + self.geometry.span();
        while va < end {
            if !is_unmapped(&self.mem, self.root, va)? {
                return Err(Error::Verify);
            }
            va += PAGE;
        }
        Ok(())
    }

    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }
    pub fn in_use(&self) -> usize {
        self.pool.in_use()
    }
    pub fn table_frames(&self) -> usize {
        self.tables.len()
    }
    pub fn mem(&self) -> &M {
        &self.mem
    }
    pub fn tlb(&self) -> &L {
        &self.tlb
    }

    /// Maps a new guarded stack.
    /// Ordinary failures are rolled back; incomplete cleanup remains represented
    /// by a pending or quarantined slot and is never silently discarded.
    pub fn create(&mut self) -> Result<VmStack, Error> {
        let token = self.pool.alloc().map_err(|_| Error::Exhausted)?;
        let slot = token.slot();
        let (base, top, guard) = (token.base(), token.top(), token.guard_base());
        let pages = self.geometry.stack_pages();

        let mut lease = match self.tables.allocator_mut().allocate_owned(
            FrameOwner::Kernel,
            AllocationConstraints {
                pages,
                alignment: PAGE,
                max_address: self.phys_limit,
            },
        ) {
            Ok(l) => l,
            Err(e) => {
                if self.pool.release_ref(&token).is_err() {
                    self.slots[slot] = Slot::Pending {
                        lease: None,
                        token,
                        flushed: true,
                    };
                    return Err(Error::PendingReclaim);
                }
                return Err(e.into());
            }
        };
        let phys = lease.physical();

        let root = self.root;
        let mapped = with_txn::<_, _, TABLES, JOURNAL, _>(&mut self.mem, &mut self.tables, |txn| {
            if !is_unmapped(&*txn.mem, root, guard)? {
                return Err(crate::u2::Error::GuardMapped);
            }
            for i in 0..pages {
                map_page(txn, root, base + i * PAGE, phys + i * PAGE, PERMS_DATA)?;
            }
            // Verified inside the transaction: a failure here still rolls everything back.
            for i in 0..pages {
                if !is_kernel_data_page(&*txn.mem, root, base + i * PAGE, phys + i * PAGE)? {
                    return Err(crate::u2::Error::Mismatch);
                }
            }
            if !is_unmapped(&*txn.mem, root, guard)? || !is_unmapped(&*txn.mem, root, top)? {
                return Err(crate::u2::Error::GuardMapped);
            }
            Ok(())
        });
        if let Err(e) = mapped {
            // TableCorrupt means rollback itself failed. PTE state is unknown:
            // retain both the physical lease and slot permanently.
            if matches!(e, crate::u2::Error::TableCorrupt) {
                self.slots[slot] = Slot::Quarantined { lease, token };
                return Err(Error::Map(e));
            }

            // Ordinary transaction errors have been rolled back. Cleanup is safe,
            // but every failed cleanup step must remain represented and retryable.
            if self
                .tables
                .allocator_mut()
                .release_owned(&mut lease)
                .is_err()
            {
                self.slots[slot] = Slot::Pending {
                    lease: Some(lease),
                    token,
                    flushed: true,
                };
                return Err(Error::PendingReclaim);
            }

            if self.pool.release_ref(&token).is_err() {
                self.slots[slot] = Slot::Pending {
                    lease: None,
                    token,
                    flushed: true,
                };
                return Err(Error::PendingReclaim);
            }

            return Err(Error::Map(e));
        }

        self.slots[slot] = Slot::Active { lease };
        Ok(VmStack {
            token: Some(token),
            instance: self.instance,
            slot,
            base,
            top,
            guard,
        })
    }

    fn check_handle(&self, s: &VmStack) -> Result<(), Error> {
        if s.instance != self.instance {
            return Err(Error::ForeignHandle);
        }
        let token = s.token.as_ref().ok_or(Error::StaleHandle)?;
        self.pool
            .validate_release(token)
            .map_err(|_| Error::StaleHandle)?;
        match self.slots.get(s.slot) {
            Some(Slot::Active { .. }) => Ok(()),
            _ => Err(Error::StaleHandle),
        }
    }

    /// Unmaps the stack, invalidates its translations, returns its frames to H2 and frees the
    /// slot. The caller must not be executing on the stack. Errors before the unmap leave the
    /// stack fully mapped and usable; after the unmap the handle is consumed and any remaining
    /// work is finished by `reclaim` (`Error::PendingReclaim`).
    pub fn destroy(&mut self, s: &mut VmStack) -> Result<(), Error> {
        self.check_handle(s)?;
        let pages = self.geometry.stack_pages();
        let (phys, slot) = match &self.slots[s.slot] {
            Slot::Active { lease } => (lease.physical(), s.slot),
            _ => return Err(Error::StaleHandle),
        };
        let (base, guard, root) = (s.base, s.guard, self.root);

        let unmapped =
            with_txn::<_, _, TABLES, JOURNAL, _>(&mut self.mem, &mut self.tables, |txn| {
                for i in 0..pages {
                    unmap_page(txn, root, base + i * PAGE, phys + i * PAGE)?;
                }
                if !is_unmapped(&*txn.mem, root, guard)? {
                    return Err(crate::u2::Error::GuardMapped);
                }
                Ok(())
            });

        if let Err(e) = unmapped {
            if matches!(e, crate::u2::Error::TableCorrupt) {
                // The rollback failed. Consume the public handle and retain ownership.
                let token = s.token.take().ok_or(Error::StaleHandle)?;
                let lease = match core::mem::replace(&mut self.slots[slot], Slot::Free) {
                    Slot::Active { lease } => lease,
                    _ => return Err(Error::StaleHandle),
                };
                self.slots[slot] = Slot::Quarantined { lease, token };
            }
            // Other errors were rolled back; the active handle remains usable.
            return Err(Error::Map(e));
        }

        // Point of no return: the PTEs are gone, so the handle is consumed.
        let token = s.token.take().ok_or(Error::StaleHandle)?;
        let lease = match core::mem::replace(&mut self.slots[slot], Slot::Free) {
            Slot::Active { lease } => lease,
            _ => return Err(Error::StaleHandle),
        };
        self.slots[slot] = Slot::Pending {
            lease: Some(lease),
            token,
            flushed: false,
        };
        self.finish_pending(slot)
    }

    /// Retries every pending slot. Returns how many slots were completed.
    pub fn reclaim(&mut self) -> Result<usize, Error> {
        let mut done = 0;
        let mut first_err = None;
        for slot in 0..self.geometry.slots() {
            if matches!(self.slots[slot], Slot::Pending { .. }) {
                match self.finish_pending(slot) {
                    Ok(()) => done += 1,
                    Err(e) => first_err = first_err.or(Some(e)),
                }
            }
        }
        match first_err {
            None => Ok(done),
            Some(e) => Err(e),
        }
    }

    pub fn pending(&self) -> usize {
        self.slots
            .iter()
            .filter(|s| matches!(s, Slot::Pending { .. }))
            .count()
    }

    fn finish_pending(&mut self, slot: usize) -> Result<(), Error> {
        let pages = self.geometry.stack_pages();
        let start = self.pool_slot_base(slot);
        let Slot::Pending {
            lease,
            token,
            flushed,
        } = &mut self.slots[slot]
        else {
            return Ok(());
        };
        if !*flushed {
            for i in 0..pages {
                if self.tlb.invalidate_page(start + i * PAGE).is_err() {
                    return Err(Error::PendingReclaim);
                }
            }
            *flushed = true;
        }
        // Frames go back only after the translations are gone.
        if let Some(held_lease) = lease.as_mut() {
            if self
                .tables
                .allocator_mut()
                .release_owned(held_lease)
                .is_err()
            {
                return Err(Error::PendingReclaim);
            }
            // H2 has consumed the handle. A later pool retry must not release it again.
            *lease = None;
        }

        if self.pool.release_ref(token).is_err() {
            return Err(Error::PendingReclaim);
        }
        self.slots[slot] = Slot::Free;
        Ok(())
    }

    fn pool_slot_base(&self, slot: usize) -> u64 {
        self.geometry.base()
            + slot as u64 * (self.geometry.stack_bytes() + crate::kstack::GUARD_BYTES)
            + crate::kstack::GUARD_BYTES
    }

    /// Full proof of the live state: active stacks are mapped to their leases and nothing else,
    /// guards and free slots are unmapped, ownership is `Kernel`, and H2/pool counts agree.
    pub fn audit(&mut self) -> Result<(), Error> {
        let pages = self.geometry.stack_pages();
        // A quarantined slot may contain partially restored mappings. Do not
        // pretend it is free, pending, or safely auditable.
        if self
            .slots
            .iter()
            .any(|s| matches!(s, Slot::Quarantined { .. }))
        {
            return Err(Error::Verify);
        }

        let mut live = 0usize;
        for slot in 0..self.geometry.slots() {
            let start = self.pool_slot_base(slot);
            let guard = start - PAGE;
            if !is_unmapped(&self.mem, self.root, guard)? {
                return Err(Error::Verify);
            }
            match &self.slots[slot] {
                Slot::Free | Slot::Pending { .. } => {
                    for i in 0..pages {
                        if !is_unmapped(&self.mem, self.root, start + i * PAGE)? {
                            return Err(Error::Verify);
                        }
                    }
                    if matches!(self.slots[slot], Slot::Pending { .. }) {
                        live += 1;
                    }
                }
                Slot::Quarantined { .. } => return Err(Error::Verify),
                Slot::Active { lease } => {
                    live += 1;
                    let phys = lease.physical();
                    if lease.pages() != pages
                        || self.tables.allocator_mut().owner_of(lease) != Ok(FrameOwner::Kernel)
                    {
                        return Err(Error::Verify);
                    }
                    for i in 0..pages {
                        if !is_kernel_data_page(
                            &self.mem,
                            self.root,
                            start + i * PAGE,
                            phys + i * PAGE,
                        )? {
                            return Err(Error::Verify);
                        }
                    }
                }
            }
        }
        if live != self.pool.in_use() {
            return Err(Error::Verify);
        }
        self.tables.allocator_mut().audit_ownership()?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn mem_mut(&mut self) -> &mut M {
        &mut self.mem
    }
    #[cfg(test)]
    pub(crate) fn tlb_mut(&mut self) -> &mut L {
        &mut self.tlb
    }
    #[cfg(test)]
    pub(crate) fn h2_stats(&mut self) -> crate::h2::stats::H2Stats {
        self.tables.allocator_mut().ownership_stats()
    }
    #[cfg(test)]
    pub(crate) fn root(&self) -> u64 {
        self.root
    }
}
