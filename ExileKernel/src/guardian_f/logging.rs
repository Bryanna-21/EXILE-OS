use super::{
    error::{Error, Result},
    event::SecurityEvent,
};
pub const LOG_CAPACITY: usize = 128;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogRecord {
    pub sequence: u64,
    pub event: SecurityEvent,
    pub checksum: u64,
}
#[derive(Clone, Copy)]
pub struct SecurityLog {
    records: [Option<LogRecord>; LOG_CAPACITY],
    head: usize,
    len: usize,
    next: u64,
    dropped: u64,
}
impl SecurityLog {
    pub const fn new() -> Self {
        Self {
            records: [None; LOG_CAPACITY],
            head: 0,
            len: 0,
            next: 1,
            dropped: 0,
        }
    }
    pub fn append(&mut self, e: SecurityEvent) -> Result<u64> {
        if self.len == LOG_CAPACITY {
            self.dropped = self.dropped.saturating_add(1);
            return Err(Error::Capacity);
        }
        let seq = self.next;
        let next = seq.checked_add(1).ok_or(Error::SequenceExhausted)?;
        let checksum = seq.rotate_left(13)
            ^ e.subject.rotate_left(7)
            ^ e.object
            ^ e.tick
            ^ (e.severity as u64);
        let i = (self.head + self.len) % LOG_CAPACITY;
        self.records[i] = Some(LogRecord {
            sequence: seq,
            event: e,
            checksum,
        });
        self.len += 1;
        self.next = next;
        Ok(seq)
    }
    pub fn pop(&mut self) -> Option<LogRecord> {
        if self.len == 0 {
            return None;
        }
        let r = self.records[self.head].take();
        self.head = (self.head + 1) % LOG_CAPACITY;
        self.len -= 1;
        r
    }
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }
    pub const fn len(&self) -> usize {
        self.len
    }
}
