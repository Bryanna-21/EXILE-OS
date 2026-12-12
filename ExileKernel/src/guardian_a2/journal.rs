//! Bounded, allocation-free event journal.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Retention rule: when full, the oldest EVICTABLE event is dropped to make
//! room. An event is evictable if it is not Critical, or if it is Critical and
//! has been acknowledged. An unread Critical event is never overwritten: if
//! nothing is evictable the new event is REFUSED, `JournalFull` is returned and
//! `refused` is incremented. Evictions are counted too, so loss is never silent.
//! Sequence numbers are assigned only to stored events and never wrap.

use super::error::{A2Error, Result};
use super::event::{Event, EventKind};
use super::types::{Generation, JOURNAL_CAPACITY, RegionId};

#[derive(Debug)]
pub struct Journal {
    buf: [Option<Event>; JOURNAL_CAPACITY],
    len: usize,
    next_seq: u64,
    /// Every event with `seq < acked_next` has been read/acknowledged.
    acked_next: u64,
    evicted: u64,
    refused: u64,
}

impl Journal {
    pub const fn new() -> Self {
        Self {
            buf: [None; JOURNAL_CAPACITY],
            len: 0,
            next_seq: 0,
            acked_next: 0,
            evicted: 0,
            refused: 0,
        }
    }

    pub fn append(
        &mut self,
        kind: EventKind,
        region: Option<RegionId>,
        generation: Generation,
        detail: u64,
    ) -> Result<u64> {
        let seq = self.next_seq;
        let following = seq
            .checked_add(1)
            .ok_or(A2Error::JournalSequenceExhausted)?;
        if self.len == JOURNAL_CAPACITY && !self.make_room() {
            self.refused = self.refused.saturating_add(1);
            return Err(A2Error::JournalFull);
        }
        let cell = self.buf.get_mut(self.len).ok_or(A2Error::JournalFull)?;
        *cell = Some(Event {
            seq,
            kind,
            region,
            generation,
            detail,
        });
        self.len = self.len.checked_add(1).ok_or(A2Error::JournalFull)?;
        self.next_seq = following;
        Ok(seq)
    }

    /// Removes the oldest evictable event (shifting the rest down, keeping
    /// order). Returns false if every stored event is an unread Critical one.
    fn make_room(&mut self) -> bool {
        let acked = self.acked_next;
        let victim = self.buf.iter().position(|e| match e {
            Some(ev) => !ev.is_critical() || ev.seq < acked,
            None => true,
        });
        let Some(i) = victim else { return false };
        let from = i.saturating_add(1);
        if from < self.len {
            self.buf.copy_within(from..self.len, i);
        }
        if let Some(last) = self.len.checked_sub(1) {
            if let Some(cell) = self.buf.get_mut(last) {
                *cell = None;
            }
            self.len = last;
        }
        self.evicted = self.evicted.saturating_add(1);
        true
    }

    /// Marks every event with `seq <= through` as read. Monotonic: it cannot
    /// un-read events and cannot acknowledge events that do not exist yet.
    pub fn acknowledge_through(&mut self, through: u64) -> Result<()> {
        let next = through
            .checked_add(1)
            .ok_or(A2Error::JournalSequenceExhausted)?;
        if next > self.next_seq {
            return Err(A2Error::JournalSequenceExhausted);
        }
        if next > self.acked_next {
            self.acked_next = next;
        }
        Ok(())
    }

    /// Test-only: positions the sequence counter to exercise exhaustion.
    #[cfg(test)]
    pub(super) fn set_next_seq_for_test(&mut self, next: u64) {
        self.next_seq = next;
    }

    // ---- read-only inspection ----

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn capacity(&self) -> usize {
        JOURNAL_CAPACITY
    }

    pub const fn next_seq(&self) -> u64 {
        self.next_seq
    }

    pub const fn acked_next(&self) -> u64 {
        self.acked_next
    }

    pub const fn evicted(&self) -> u64 {
        self.evicted
    }

    pub const fn refused(&self) -> u64 {
        self.refused
    }

    pub fn iter(&self) -> impl Iterator<Item = &Event> {
        self.buf.iter().flatten()
    }

    pub fn get_by_seq(&self, seq: u64) -> Option<&Event> {
        self.iter().find(|e| e.seq == seq)
    }

    pub fn unread_critical(&self) -> usize {
        self.iter()
            .filter(|e| e.is_critical() && e.seq >= self.acked_next)
            .count()
    }
}
