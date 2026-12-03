//! Fixed-capacity, generation-checked resource ownership registry.
use super::resource::{ResourceError, ResourceOwner, ResourceRange};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryError { Full, Conflict, StaleLease, GenerationExhausted, InvalidRange(ResourceError) }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceLease { slot: u16, generation: u32, owner: ResourceOwner, range: ResourceRange }
impl ResourceLease {
    pub const fn owner(self) -> ResourceOwner { self.owner }
    pub const fn range(self) -> ResourceRange { self.range }
}
#[derive(Debug, Clone, Copy)]
struct Entry { lease: ResourceLease }

pub struct ResourceManager<const N: usize> {
    entries: [Option<Entry>; N],
    generations: [u32; N],
}
impl<const N: usize> ResourceManager<N> {
    pub const fn new() -> Self { Self { entries: [None; N], generations: [1; N] } }
    pub const fn len(&self) -> usize { self.entries_len() }
    const fn entries_len(&self) -> usize { let mut i=0; let mut n=0; while i<N { if self.entries[i].is_some(){n+=1;} i+=1;} n }
    pub fn reserve(&mut self, owner: ResourceOwner, range: ResourceRange) -> Result<ResourceLease, RegistryError> {
        range.validate().map_err(RegistryError::InvalidRange)?;
        if self.entries.iter().flatten().any(|e| e.lease.range.overlaps(range)) { return Err(RegistryError::Conflict); }
        let slot = self.entries.iter().position(Option::is_none).ok_or(RegistryError::Full)?;
        let generation = self.generations[slot];
        if generation == 0 { return Err(RegistryError::GenerationExhausted); }
        let lease = ResourceLease { slot: u16::try_from(slot).map_err(|_| RegistryError::Full)?, generation, owner, range };
        self.entries[slot] = Some(Entry { lease });
        Ok(lease)
    }
    /// Atomically reserves all requested ranges. On any error the manager is unchanged.
    pub fn reserve_batch<const M: usize>(&mut self, owner: ResourceOwner, ranges: [Option<ResourceRange>; M]) -> Result<[Option<ResourceLease>; M], RegistryError> {
        let mut trial = self.clone_for_transaction();
        let mut leases = [None; M];
        for (i, range) in ranges.into_iter().enumerate() {
            if let Some(range) = range { leases[i] = Some(trial.reserve(owner, range)?); }
        }
        *self = trial;
        Ok(leases)
    }
    pub fn release(&mut self, lease: ResourceLease) -> Result<(), RegistryError> {
        let i = usize::from(lease.slot);
        let entry = self.entries.get(i).and_then(|e| *e).ok_or(RegistryError::StaleLease)?;
        if entry.lease.generation != lease.generation || entry.lease.owner != lease.owner || entry.lease.range != lease.range { return Err(RegistryError::StaleLease); }
        let next_generation = self.generations[i].checked_add(1).ok_or(RegistryError::GenerationExhausted)?;
        self.entries[i] = None;
        self.generations[i] = next_generation;
        Ok(())
    }
    pub fn owned_by(&self, owner: ResourceOwner) -> impl Iterator<Item=ResourceLease> + '_ {
        self.entries.iter().flatten().filter(move |e| e.lease.owner == owner).map(|e| e.lease)
    }
    fn clone_for_transaction(&self) -> Self { Self { entries: self.entries, generations: self.generations } }
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservationTransactionError { Reserve(RegistryError), InvalidRequest }
/// Atomically reserve a set of optional BAR ranges. On any error the manager is unchanged.
pub fn reserve_bar_set<const N: usize, const B: usize>(
    manager: &mut ResourceManager<N>, owner: ResourceOwner, bars: [Option<ResourceRange>; B],
) -> Result<[Option<ResourceLease>; B], ReservationTransactionError> {
    if bars.iter().flatten().any(|r| r.start >= r.end) { return Err(ReservationTransactionError::InvalidRequest); }
    manager.reserve_batch(owner, bars).map_err(ReservationTransactionError::Reserve)
}
/// Releases in reverse acquisition order. On failure, remaining leases are retained for retry.
pub fn release_bar_set<const N: usize, const B: usize>(
    manager: &mut ResourceManager<N>, leases: &mut [Option<ResourceLease>; B],
) -> Result<(), RegistryError> {
    for slot in (0..B).rev() {
        if let Some(lease) = leases[slot] { manager.release(lease)?; leases[slot] = None; }
    }
    Ok(())
}
