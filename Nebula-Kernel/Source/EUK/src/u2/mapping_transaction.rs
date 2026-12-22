//! Transactional page-table writes with rollback (U2).
//!
//! A `Txn` journals the previous value of every entry it overwrites in a table that existed
//! before the transaction, and remembers the table-frame mark. `rollback` restores the journal
//! newest-first and returns every frame allocated since the mark. Writes into tables created
//! inside the same transaction need no journal: rolling back frees those tables entirely.
use super::table_allocator::TableFrames;
use super::Error;
use crate::d5_address_space::{FrameAlloc, PhysMem};
use crate::nebula_memory_contract::{PhysAddr, PhysicalMemory};

#[must_use = "a transaction must be committed or rolled back"]
pub struct Txn<'a, M: PhysMem, F: FrameAlloc, const T: usize, const J: usize> {
    pub mem: &'a mut M,
    pub tables: &'a mut TableFrames<F, T>,
    mark: usize,
    journal: [(u64, u64); J],
    jlen: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub tables_allocated: usize,
    pub journaled_writes: usize,
}

impl<'a, M: PhysMem, F: FrameAlloc, const T: usize, const J: usize> Txn<'a, M, F, T, J> {
    pub fn begin(mem: &'a mut M, tables: &'a mut TableFrames<F, T>) -> Self {
        let mark = tables.len();
        Self {
            mem,
            tables,
            mark,
            journal: [(0, 0); J],
            jlen: 0,
        }
    }

    pub fn alloc_table(&mut self) -> Result<u64, Error> {
        self.tables.alloc(self.mem)
    }

    pub fn read(&self, pa: u64) -> Result<u64, Error> {
        Ok(self.mem.read_u64(PhysAddr::new(pa)?)?)
    }

    /// True when `table_pa` was allocated inside this transaction.
    pub fn is_new_table(&self, table_pa: u64) -> bool {
        self.tables.owns_since(self.mark, table_pa)
    }

    /// Writes one entry. `entry_pa` must be 8-byte aligned inside a table frame.
    pub fn write_entry(&mut self, entry_pa: u64, value: u64) -> Result<(), Error> {
        let table = entry_pa & !0xfff;
        if !self.is_new_table(table) {
            if self.jlen == J {
                return Err(Error::JournalFull);
            }
            let old = self.mem.read_u64(PhysAddr::new(entry_pa)?)?;
            self.journal[self.jlen] = (entry_pa, old);
            self.jlen += 1;
        }
        self.mem.write_u64(PhysAddr::new(entry_pa)?, value)?;
        Ok(())
    }

    pub fn commit(self) -> Summary {
        Summary {
            tables_allocated: self.tables.len() - self.mark,
            journaled_writes: self.jlen,
        }
    }

    /// Restores every journaled entry and frees every table allocated in this transaction.
    pub fn rollback(self) -> Result<(), Error> {
        let mut i = self.jlen;
        while i > 0 {
            i -= 1;
            let (pa, old) = self.journal[i];
            if PhysAddr::new(pa)
                .and_then(|address| self.mem.write_u64(address, old))
                .is_err()
            {
                // A page-table entry may still reference a newly allocated table.
                // Retain transaction frames rather than free a potentially live table.
                return Err(Error::TableCorrupt);
            }
        }
        self.tables.truncate_to(self.mark)?;
        Ok(())
    }
}

/// Runs `f` in a transaction: commit on `Ok`, rollback on `Err`. A failed rollback is reported
/// as `TableCorrupt`, which is strictly more severe than the original error.
pub fn with_txn<M, F, const T: usize, const J: usize, R>(
    mem: &mut M,
    tables: &mut TableFrames<F, T>,
    f: impl FnOnce(&mut Txn<'_, M, F, T, J>) -> Result<R, Error>,
) -> Result<(R, Summary), Error>
where
    M: PhysMem,
    F: FrameAlloc,
{
    let mut txn = Txn::<M, F, T, J>::begin(mem, tables);
    match f(&mut txn) {
        Ok(v) => Ok((v, txn.commit())),
        Err(e) => match txn.rollback() {
            Ok(()) => Err(e),
            Err(_) => Err(Error::TableCorrupt),
        },
    }
}
