use super::{candidate::Candidate, error::H3Error};
pub struct ReclaimQueue<const N: usize> { entries: [Option<Candidate>; N], head: usize, len: usize, limit: usize }
impl<const N: usize> ReclaimQueue<N> {
    pub fn new() -> Self { Self { entries: [None; N], head: 0, len: 0, limit: N } }
    pub fn with_limit(limit: usize) -> Result<Self, H3Error> {
        if limit == 0 || limit > N { return Err(H3Error::Capacity); }
        Ok(Self { entries: [None; N], head: 0, len: 0, limit })
    }
    pub fn push(&mut self, value: Candidate) -> Result<(), H3Error> {
        if self.len == self.limit { return Err(H3Error::QueueFull); }
        let tail = (self.head + self.len) % N.max(1);
        self.entries[tail] = Some(value);
        self.len += 1;
        Ok(())
    }
    pub fn pop(&mut self) -> Option<Candidate> {
        if self.len == 0 { return None; }
        let item = self.entries[self.head].take();
        self.head = (self.head + 1) % N.max(1);
        self.len -= 1;
        item
    }
    /// Remove all queued copies of one allocation and compact the ring.
    pub fn remove(&mut self, id: super::record::AllocationId) -> bool {
        if self.len == 0 { return false; }
        let mut compacted = [None; N];
        let mut kept = 0usize;
        let mut removed = false;
        for offset in 0..self.len {
            let index = (self.head + offset) % N.max(1);
            if let Some(candidate) = self.entries[index] {
                if candidate.id == id {
                    removed = true;
                } else {
                    compacted[kept] = Some(candidate);
                    kept += 1;
                }
            }
        }
        self.entries = compacted;
        self.head = 0;
        self.len = kept;
        removed
    }
    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }
}
impl<const N: usize> Default for ReclaimQueue<N> { fn default() -> Self { Self::new() } }
