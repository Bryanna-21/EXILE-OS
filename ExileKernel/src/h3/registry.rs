use crate::h2::{handle::H2FrameHandle, owner::FrameOwner};
use super::{error::H3Error, priority::Priority, record::{AllocationId, AllocationRecord}, state::LifecycleState};

pub struct Registry<const N: usize> {
    pub(crate) entries: [Option<AllocationRecord>; N],
    generations: [u32; N],
    retired: [bool; N],
}
impl<const N: usize> Registry<N> {
    pub fn new() -> Self {
        Self { entries: core::array::from_fn(|_| None), generations: [1; N], retired: [false; N] }
    }
    pub fn insert(&mut self, handle: H2FrameHandle, owner: FrameOwner, priority: Priority,
        reclaimable: bool) -> Result<AllocationId, (H3Error, H2FrameHandle)> {
        let Some(slot) = self.entries.iter().enumerate()
            .find(|(i, e)| e.is_none() && !self.retired[*i]).map(|(i, _)| i) else {
                return Err((H3Error::Capacity, handle));
            };
        let generation = self.generations[slot];
        let pages = handle.pages();
        self.entries[slot] = Some(AllocationRecord { handle: Some(handle), owner, generation,
            pages, priority, reclaimable, references: 0, pins: 0,
            state: LifecycleState::Registered, transaction: None, attempts: 0, last_error: None });
        Ok(AllocationId { slot, generation })
    }
    pub fn get(&self, id: AllocationId) -> Result<&AllocationRecord, H3Error> {
        super::generation::validate(*self.generations.get(id.slot).ok_or(H3Error::InvalidId)?, id.generation)?;
        self.entries.get(id.slot).and_then(Option::as_ref).ok_or(H3Error::InvalidId)
    }
    pub fn get_mut(&mut self, id: AllocationId) -> Result<&mut AllocationRecord, H3Error> {
        super::generation::validate(*self.generations.get(id.slot).ok_or(H3Error::InvalidId)?, id.generation)?;
        self.entries.get_mut(id.slot).and_then(Option::as_mut).ok_or(H3Error::InvalidId)
    }
    pub fn remove_reclaimed(&mut self, id: AllocationId) -> Result<(), H3Error> {
        let record = self.get(id)?;
        if record.state != LifecycleState::Reclaimed || record.handle.is_some() {
            return Err(H3Error::InvariantViolation);
        }
        self.entries[id.slot] = None;
        match super::generation::advance(self.generations[id.slot]) {
            Ok(next) => self.generations[id.slot] = next,
            Err(_) => self.retired[id.slot] = true,
        }
        Ok(())
    }
    pub fn iter(&self) -> impl Iterator<Item = (AllocationId, &AllocationRecord)> {
        self.entries.iter().enumerate().filter_map(move |(slot, entry)| {
            entry.as_ref().map(|record| (AllocationId { slot, generation: record.generation }, record))
        })
    }
    pub fn capacity(&self) -> usize { N }
    pub fn can_insert(&self) -> bool {
        self.entries.iter().enumerate().any(|(i, entry)| entry.is_none() && !self.retired[i])
    }
    pub fn live(&self) -> usize { self.entries.iter().flatten().count() }
}
impl<const N: usize> Default for Registry<N> { fn default() -> Self { Self::new() } }
