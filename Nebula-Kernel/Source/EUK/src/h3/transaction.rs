use super::{error::H3Error, record::AllocationId};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransactionId(pub u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionState { Prepared, Executing, Committed, Partial, Aborted }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReclaimTransaction {
    pub id: TransactionId,
    pub allocation: AllocationId,
    pub state: TransactionState,
    pub released_pages: u64,
}
impl ReclaimTransaction {
    pub fn begin(id: TransactionId, allocation: AllocationId) -> Self {
        Self { id, allocation, state: TransactionState::Prepared, released_pages: 0 }
    }
    pub fn transition(&mut self, next: TransactionState) -> Result<(), H3Error> {
        use TransactionState::*;
        let valid = matches!((self.state, next),
            (Prepared, Executing | Aborted) | (Executing, Committed | Partial | Aborted));
        if !valid { return Err(H3Error::TransactionConflict); }
        self.state = next;
        Ok(())
    }
    pub fn commit_release(&mut self, pages: u64) -> Result<(), H3Error> {
        self.released_pages = self.released_pages.checked_add(pages).ok_or(H3Error::ArithmeticOverflow)?;
        Ok(())
    }
}
