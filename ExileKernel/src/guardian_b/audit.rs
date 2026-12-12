use super::{
    context::AccessContext,
    decision::Decision,
    error::{Error, Result},
    ids::Generation,
};
pub const CAPACITY: usize = 64;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub sequence: u64,
    pub generation: Generation,
    pub subject: u32,
    pub resource: u32,
    pub operation: u32,
    pub epoch: u64,
    pub allowed: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Audit {
    events: [Option<Event>; CAPACITY],
    len: usize,
    next: u64,
    faulted: bool,
}
impl Audit {
    pub const fn new() -> Self {
        Self {
            events: [None; CAPACITY],
            len: 0,
            next: 1,
            faulted: false,
        }
    }
    pub const fn len(&self) -> usize {
        self.len
    }
    pub const fn faulted(&self) -> bool {
        self.faulted
    }
    pub fn event(&self, i: usize) -> Option<Event> {
        if i < self.len { self.events[i] } else { None }
    }
    pub fn push(&mut self, d: Decision, c: &AccessContext, g: Generation) -> Result<()> {
        if self.len == CAPACITY {
            self.faulted = true;
            return Err(Error::Audit);
        }
        let seq = self.next;
        self.next = match self.next.checked_add(1) {
            Some(v) => v,
            None => {
                self.faulted = true;
                return Err(Error::Generation);
            }
        };
        self.events[self.len] = Some(Event {
            sequence: seq,
            generation: g,
            subject: c.subject.id.get(),
            resource: c.resource.id.get(),
            operation: c.operation.id.get(),
            epoch: c.epoch,
            allowed: d.allowed(),
        });
        self.len += 1;
        Ok(())
    }
}
impl Default for Audit {
    fn default() -> Self {
        Self::new()
    }
}
