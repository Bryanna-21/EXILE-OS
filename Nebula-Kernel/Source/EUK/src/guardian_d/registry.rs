use super::{
    error::{Error, Result},
    identity::ProcessIdentity,
    process::ProcessRecord,
};
pub const PROCESS_CAPACITY: usize = 64;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessRegistry {
    entries: [Option<ProcessRecord>; PROCESS_CAPACITY],
    len: usize,
}
impl ProcessRegistry {
    pub const fn new() -> Self {
        Self {
            entries: [None; PROCESS_CAPACITY],
            len: 0,
        }
    }
    pub const fn len(&self) -> usize {
        self.len
    }
    pub fn register(&mut self, r: ProcessRecord) -> Result<()> {
        if self.entries[..self.len]
            .iter()
            .flatten()
            .any(|x| x.identity.same_slot(r.identity))
        {
            return Err(Error::DuplicateIdentity);
        }
        if self.len == PROCESS_CAPACITY {
            return Err(Error::TableFull);
        }
        self.entries[self.len] = Some(r);
        self.len += 1;
        Ok(())
    }
    pub fn find(&self, id: ProcessIdentity) -> Option<ProcessRecord> {
        self.entries[..self.len]
            .iter()
            .flatten()
            .find(|r| r.identity.same_instance(id))
            .copied()
    }
    pub fn get_mut(&mut self, id: ProcessIdentity) -> Option<&mut ProcessRecord> {
        self.entries[..self.len]
            .iter_mut()
            .flatten()
            .find(|r| r.identity.same_instance(id))
    }
    pub fn remove(&mut self, id: ProcessIdentity) -> Result<ProcessRecord> {
        let i = self.entries[..self.len]
            .iter()
            .position(|v| v.map(|r| r.identity.same_instance(id)).unwrap_or(false))
            .ok_or(Error::UnknownProcess)?;
        let r = self.entries[i].take().ok_or(Error::UnknownProcess)?;
        self.len -= 1;
        if i != self.len {
            self.entries[i] = self.entries[self.len].take()
        }
        Ok(r)
    }
}
impl Default for ProcessRegistry {
    fn default() -> Self {
        Self::new()
    }
}
