use crate::j4::errors::J4Error;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagnosticRecord {
    pub sequence: u64,
    pub reason: J4Error,
}
pub struct DiagnosticRing<const N: usize> {
    records: [Option<DiagnosticRecord>; N],
    next: usize,
    len: usize,
    sequence: u64,
}
impl<const N: usize> DiagnosticRing<N> {
    pub const fn new() -> Self {
        Self {
            records: [None; N],
            next: 0,
            len: 0,
            sequence: 0,
        }
    }
    pub fn push(&mut self, reason: J4Error) -> Result<(), J4Error> {
        if N == 0 {
            return Err(J4Error::Capacity);
        }
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or(J4Error::CounterOverflow)?;
        self.records[self.next] = Some(DiagnosticRecord { sequence, reason });
        self.next = (self.next + 1) % N;
        self.len = (self.len + 1).min(N);
        self.sequence = sequence;
        Ok(())
    }
    pub const fn len(&self) -> usize {
        self.len
    }
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn get(&self, index: usize) -> Option<DiagnosticRecord> {
        if index >= self.len {
            return None;
        }
        let start = if self.len == N { self.next } else { 0 };
        self.records[(start + index) % N]
    }
}
