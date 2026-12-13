use super::{
    classification::{ThreatClass, classify},
    error::{Error, Result},
    event::{EventKind, SecurityEvent},
};
pub const EVENT_CAPACITY: usize = 128;
#[derive(Clone, Copy)]
pub struct ThreatMonitor {
    events: [Option<SecurityEvent>; EVENT_CAPACITY],
    len: usize,
    head: usize,
    dropped: u64,
}
impl ThreatMonitor {
    pub const fn new() -> Self {
        Self {
            events: [None; EVENT_CAPACITY],
            len: 0,
            head: 0,
            dropped: 0,
        }
    }
    pub fn record(&mut self, e: SecurityEvent) -> Result<ThreatClass> {
        if self.len == EVENT_CAPACITY {
            self.dropped = self.dropped.saturating_add(1);
            return Err(Error::Capacity);
        }
        let n = self.events[..EVENT_CAPACITY]
            .iter()
            .flatten()
            .filter(|x| {
                x.subject == e.subject && x.kind == e.kind && e.tick.saturating_sub(x.tick) <= 100
            })
            .count() as u32;
        let i = (self.head + self.len) % EVENT_CAPACITY;
        self.events[i] = Some(e);
        self.len += 1;
        Ok(classify(e, n + 1))
    }
    pub fn pop(&mut self) -> Option<SecurityEvent> {
        if self.len == 0 {
            return None;
        }
        let e = self.events[self.head].take();
        self.head = (self.head + 1) % EVENT_CAPACITY;
        self.len -= 1;
        e
    }
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }
    pub const fn len(&self) -> usize {
        self.len
    }
    pub fn component_failure(&mut self, subsystem: super::event::Subsystem, tick: u64) {
        let _ = self.record(SecurityEvent {
            subsystem,
            kind: EventKind::ComponentFailure,
            severity: 4,
            subject: 0,
            object: 0,
            tick,
        });
    }
}
impl Default for ThreatMonitor {
    fn default() -> Self {
        Self::new()
    }
}
