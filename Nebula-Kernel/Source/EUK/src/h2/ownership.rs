//! Reference-counted, pinned ownership over the existing H1 frame allocator.
//! This layer never interprets a raw physical address as proof of ownership.
use crate::frame_alloc::FrameAllocator;
use core::sync::atomic::{AtomicU64, Ordering};
static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);
use super::{
    constraints::AllocationConstraints,
    error::H2Error,
    handle::H2FrameHandle,
    metadata::{AllocationRecord, LeaseRecord},
    owner::FrameOwner,
    pin::PinGuard,
    refcount,
    stats::{H2Stats, OwnershipStats},
};

#[must_use = "H2Memory owns live frame leases and pins; keep it alive until all are released"]
pub struct H2Memory<'a, const R: usize, const A: usize, const N: usize> {
    allocator: &'a mut FrameAllocator<R, A>,
    allocations: [Option<AllocationRecord>; N],
    leases: [Option<LeaseRecord>; N],
    generations: [u32; N],
    retired: [bool; N],
    next_lease_id: u64,
    instance_id: Option<u64>,
    closed: bool,
}
/// Read-only ownership facts for one validated lease. This grants no release authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct H2OwnershipSnapshot {
    pub slot: usize,
    pub generation: u32,
    pub lease_id: u64,
    pub instance_id: u64,
    pub physical: u64,
    pub pages: u64,
    pub owner: FrameOwner,
    pub references: u32,
    pub pins: u32,
}

impl<'a, const R: usize, const A: usize, const N: usize> H2Memory<'a, R, A, N> {
    pub fn new(allocator: &'a mut FrameAllocator<R, A>) -> Self {
        let mut current = NEXT_INSTANCE_ID.load(Ordering::Relaxed);
        let instance_id = loop {
            let Some(updated) = current.checked_add(1) else {
                break None;
            };
            match NEXT_INSTANCE_ID.compare_exchange(
                current,
                updated,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(old) => break Some(old),
                Err(actual) => current = actual,
            }
        };
        Self {
            allocator,
            allocations: [None; N],
            leases: [None; N],
            generations: [1; N],
            retired: [false; N],
            next_lease_id: 1,
            instance_id,
            closed: false,
        }
    }
    fn ensure_open(&self) -> Result<(), H2Error> {
        if self.closed {
            Err(H2Error::Closed)
        } else {
            Ok(())
        }
    }
    fn instance_id(&self) -> Result<u64, H2Error> {
        self.ensure_open()?;
        self.instance_id.ok_or(H2Error::InstanceIdExhausted)
    }
    fn lease_slot(&self) -> Result<usize, H2Error> {
        self.leases
            .iter()
            .position(Option::is_none)
            .ok_or(H2Error::MetadataExhausted)
    }
    fn allocation_slot(&self) -> Result<usize, H2Error> {
        self.allocations
            .iter()
            .position(Option::is_none)
            .filter(|i| !self.retired[*i])
            .ok_or(H2Error::MetadataExhausted)
    }
    fn new_lease_id(&mut self) -> Result<u64, H2Error> {
        let id = self.next_lease_id;
        self.next_lease_id = id.checked_add(1).ok_or(H2Error::LeaseIdExhausted)?;
        Ok(id)
    }
    pub fn allocate(
        &mut self,
        owner: FrameOwner,
        constraints: AllocationConstraints,
    ) -> Result<H2FrameHandle, H2Error> {
        self.ensure_open()?;
        let instance_id = self.instance_id()?;
        let c = constraints.validate()?;
        let aslot = self.allocation_slot()?;
        let lslot = self.lease_slot()?;
        let lease_id = self.next_lease_id;
        let next = lease_id.checked_add(1).ok_or(H2Error::LeaseIdExhausted)?;
        let token = self.allocator.allocate_aligned(c.pages, c.alignment)?;
        let end = token.end()?;
        if end > c.max_address {
            self.allocator.release(token)?;
            return Err(H2Error::AddressLimit);
        }
        let generation = self.generations[aslot];
        self.allocations[aslot] = Some(AllocationRecord {
            token,
            owner,
            references: 1,
            pins: 0,
            pending_release: false,
        });
        self.leases[lslot] = Some(LeaseRecord {
            allocation_slot: aslot,
            generation,
            lease_id,
        });
        self.next_lease_id = next;
        Ok(H2FrameHandle {
            slot: lslot,
            generation,
            lease_id,
            instance_id,
            physical: token.start,
            pages: token.pages,
            active: true,
        })
    }
    fn resolve(&self, h: &H2FrameHandle) -> Result<(usize, AllocationRecord), H2Error> {
        self.ensure_open()?;
        if !h.active || self.instance_id()? != h.instance_id {
            return Err(H2Error::StaleHandle);
        }
        let l = self
            .leases
            .get(h.slot)
            .and_then(|x| *x)
            .ok_or(H2Error::StaleHandle)?;
        if l.generation != h.generation || l.lease_id != h.lease_id {
            return Err(H2Error::StaleHandle);
        }
        let r = self
            .allocations
            .get(l.allocation_slot)
            .and_then(|x| *x)
            .ok_or(H2Error::StaleHandle)?;
        if self.generations[l.allocation_slot] != h.generation
            || r.token.start != h.physical
            || r.token.pages != h.pages
        {
            return Err(H2Error::StaleHandle);
        }
        Ok((l.allocation_slot, r))
    }
    pub fn validate(&self, h: &H2FrameHandle) -> bool {
        self.resolve(h).is_ok()
    }
    /// Returns ownership counters only after validating the complete H2 handle identity.
    /// The snapshot is observational and cannot be used to release or reconstruct a handle.
    pub fn ownership_snapshot(&self, h: &H2FrameHandle) -> Result<H2OwnershipSnapshot, H2Error> {
        let (_, record) = self.resolve(h)?;
        Ok(H2OwnershipSnapshot {
            slot: h.slot,
            generation: h.generation,
            lease_id: h.lease_id,
            instance_id: h.instance_id,
            physical: h.physical,
            pages: h.pages,
            owner: record.owner,
            references: record.references,
            pins: record.pins,
        })
    }
    pub fn retain(&mut self, h: &H2FrameHandle) -> Result<H2FrameHandle, H2Error> {
        let (aslot, mut r) = self.resolve(h)?;
        let lslot = self.lease_slot()?;
        let id = self.new_lease_id()?;
        r.references = refcount::retain(r.references)?;
        self.allocations[aslot] = Some(r);
        self.leases[lslot] = Some(LeaseRecord {
            allocation_slot: aslot,
            generation: h.generation,
            lease_id: id,
        });
        Ok(H2FrameHandle {
            slot: lslot,
            generation: h.generation,
            lease_id: id,
            instance_id: h.instance_id,
            physical: r.token.start,
            pages: r.token.pages,
            active: true,
        })
    }
    pub fn transition(
        &mut self,
        h: &H2FrameHandle,
        expected: FrameOwner,
        next: FrameOwner,
    ) -> Result<(), H2Error> {
        let (slot, mut r) = self.resolve(h)?;
        if r.owner != expected {
            return Err(H2Error::OwnershipMismatch);
        }
        r.owner = next;
        self.allocations[slot] = Some(r);
        Ok(())
    }
    pub fn owner(&self, h: &H2FrameHandle) -> Result<FrameOwner, H2Error> {
        Ok(self.resolve(h)?.1.owner)
    }
    pub fn pin(&mut self, h: &H2FrameHandle) -> Result<PinGuard, H2Error> {
        let (slot, mut r) = self.resolve(h)?;
        r.pins = refcount::add_pin(r.pins)?;
        self.allocations[slot] = Some(r);
        Ok(PinGuard {
            slot,
            generation: h.generation,
            instance_id: h.instance_id,
            active: true,
        })
    }
    pub fn release(&mut self, h: &mut H2FrameHandle) -> Result<(), H2Error> {
        let (slot, mut r) = self.resolve(h)?;
        let remaining = refcount::drop_reference(r.references)?;
        if remaining == 0 && r.pins == 0 {
            self.allocator.release(r.token)?;
            self.allocations[slot] = None;
            self.advance_generation(slot);
        } else {
            r.references = remaining;
            r.pending_release = remaining == 0;
            self.allocations[slot] = Some(r);
        }
        self.leases[h.slot] = None;
        h.active = false;
        Ok(())
    }
    pub fn unpin(&mut self, guard: &mut PinGuard) -> Result<(), H2Error> {
        self.ensure_open()?;
        if !guard.active || self.instance_id()? != guard.instance_id {
            return Err(H2Error::StaleHandle);
        }
        let mut r = self
            .allocations
            .get(guard.slot)
            .and_then(|x| *x)
            .ok_or(H2Error::StaleHandle)?;
        if self.generations[guard.slot] != guard.generation {
            return Err(H2Error::StaleHandle);
        }
        let remaining = refcount::drop_pin(r.pins)?;
        if remaining == 0 && r.references == 0 {
            self.allocator.release(r.token)?;
            self.allocations[guard.slot] = None;
            self.advance_generation(guard.slot);
        } else {
            r.pins = remaining;
            self.allocations[guard.slot] = Some(r);
        }
        guard.active = false;
        Ok(())
    }
    fn advance_generation(&mut self, slot: usize) {
        if let Some(next) = self.generations[slot].checked_add(1) {
            self.generations[slot] = next;
        } else {
            self.retired[slot] = true;
        }
    }
    pub fn stats(&self) -> H2Stats {
        let mut o = OwnershipStats::default();
        for r in self.allocations.iter().flatten() {
            o.live_allocations += 1;
            o.shared_allocations += if r.references > 1 { 1 } else { 0 };
            o.pinned_allocations += if r.pins > 0 { 1 } else { 0 };
            o.pending_release_allocations += if r.pending_release { 1 } else { 0 };
        }
        o.live_leases = self.leases.iter().flatten().count();
        H2Stats {
            frames: self.allocator.stats(),
            ownership: o,
        }
    }
    pub fn audit(&self) -> Result<(), H2Error> {
        self.allocator.audit().map_err(H2Error::Allocator)?;
        for (i, entry) in self.allocations.iter().enumerate() {
            if let Some(r) = entry {
                if r.references as usize
                    != self
                        .leases
                        .iter()
                        .flatten()
                        .filter(|l| l.allocation_slot == i && l.generation == self.generations[i])
                        .count()
                    || r.pending_release != (r.references == 0)
                    || (r.references == 0 && r.pins == 0)
                {
                    return Err(H2Error::InvariantViolation);
                }
            }
        }
        for l in self.leases.iter().flatten() {
            if self
                .allocations
                .get(l.allocation_slot)
                .and_then(|x| *x)
                .is_none()
                || self.generations[l.allocation_slot] != l.generation
            {
                return Err(H2Error::InvariantViolation);
            }
        }
        Ok(())
    }
    pub fn shutdown(&mut self) -> Result<(), H2Error> {
        if self.closed {
            return Ok(());
        }
        if self.allocations.iter().any(Option::is_some) || self.leases.iter().any(Option::is_some) {
            return Err(H2Error::Busy);
        }
        self.allocator.audit().map_err(H2Error::Allocator)?;
        self.closed = true;
        Ok(())
    }
}
