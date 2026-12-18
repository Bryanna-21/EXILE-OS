use super::{
    error::H4Error,
    generation,
    lifecycle::Lifecycle,
    resource::ResourceRecord,
    types::{ResourceId, ResourceIdentity, ResourceKind, ResourceSnapshot},
};
use crate::h2::FrameOwner;

pub struct Registry<const N: usize> {
    entries: [Option<ResourceRecord>; N],
    generations: [u32; N],
    retired: [bool; N],
}
impl<const N: usize> Registry<N> {
    pub const fn new() -> Self {
        Self {
            entries: [None; N],
            generations: [1; N],
            retired: [false; N],
        }
    }
    pub fn insert(
        &mut self,
        identity: ResourceIdentity,
        owner: FrameOwner,
        kind: ResourceKind,
        lifecycle: Lifecycle,
        references: u32,
        pins: u32,
    ) -> Result<ResourceId, H4Error> {
        if identity.physical == 0
            || identity.pages == 0
            || identity.lease_id == 0
            || identity.instance_id == 0
            || references != 1
            || pins != 0
        {
            return Err(H4Error::InvalidIdentity);
        }
        if self
            .entries
            .iter()
            .flatten()
            .any(|r| r.identity == identity)
        {
            return Err(H4Error::DuplicateResource);
        }
        let slot = self
            .entries
            .iter()
            .enumerate()
            .find(|(i, e)| e.is_none() && !self.retired[*i])
            .map(|(i, _)| i)
            .ok_or(H4Error::Capacity)?;
        let id = ResourceId {
            slot,
            generation: self.generations[slot],
        };
        self.entries[slot] = Some(ResourceRecord {
            id,
            identity,
            owner,
            kind,
            lifecycle,
            references,
            pins,
        });
        Ok(id)
    }
    pub fn find(&self, identity: ResourceIdentity) -> Option<ResourceId> {
        self.entries
            .iter()
            .flatten()
            .find(|r| r.identity == identity)
            .map(|r| r.id)
    }
    pub fn get(&self, id: ResourceId) -> Result<&ResourceRecord, H4Error> {
        generation::validate(
            *self
                .generations
                .get(id.slot)
                .ok_or(H4Error::StaleGeneration)?,
            id.generation,
        )?;
        self.entries
            .get(id.slot)
            .and_then(Option::as_ref)
            .ok_or(H4Error::StaleGeneration)
    }
    pub fn transition(&mut self, id: ResourceId, next: Lifecycle) -> Result<(), H4Error> {
        generation::validate(
            *self
                .generations
                .get(id.slot)
                .ok_or(H4Error::StaleGeneration)?,
            id.generation,
        )?;
        let record = self
            .entries
            .get_mut(id.slot)
            .and_then(Option::as_mut)
            .ok_or(H4Error::StaleGeneration)?;
        record.lifecycle.transition(next)
    }
    pub fn snapshot(&self, id: ResourceId) -> Result<ResourceSnapshot, H4Error> {
        Ok(self.get(id)?.snapshot())
    }
    pub fn remove_reclaimed(&mut self, id: ResourceId) -> Result<(), H4Error> {
        let record = self.get(id)?;
        if record.lifecycle != Lifecycle::Reclaimed {
            return Err(H4Error::InvalidTransition);
        }
        self.entries[id.slot] = None;
        match generation::advance(self.generations[id.slot]) {
            Ok(next) => self.generations[id.slot] = next,
            Err(_) => self.retired[id.slot] = true,
        }
        Ok(())
    }
    pub fn iter(&self) -> impl Iterator<Item = &ResourceRecord> {
        self.entries.iter().flatten()
    }
    pub fn live(&self) -> usize {
        self.entries.iter().flatten().count()
    }
    pub const fn capacity(&self) -> usize {
        N
    }
    pub fn audit(&self) -> Result<(), H4Error> {
        for (i, entry) in self.entries.iter().enumerate() {
            if let Some(record) = entry {
                generation::validate(self.generations[i], record.id.generation)?;
                if record.id.slot != i
                    || record.references != 1
                    || record.pins != 0
                    || record.identity.physical == 0
                    || record.identity.pages == 0
                {
                    return Err(H4Error::RegistryCorrupt);
                }
                if self.entries[i + 1..]
                    .iter()
                    .flatten()
                    .any(|other| other.identity == record.identity)
                {
                    return Err(H4Error::DuplicateResource);
                }
            }
        }
        Ok(())
    }
}
impl<const N: usize> Default for Registry<N> {
    fn default() -> Self {
        Self::new()
    }
}
