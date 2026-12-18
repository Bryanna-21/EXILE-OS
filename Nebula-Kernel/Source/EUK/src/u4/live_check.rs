//! Proves, against the live page tables, that every trap-path data object is mapped the way the
//! CPU needs it: present, supervisor-only, writable (the TSS busy bit is written by `ltr`, and
//! stacks are written by pushes) and non-executable. Uses the read-only U2 table walker.
use super::trap_memory::TrapMemory;
use super::Error;
use crate::d5_address_space::PhysMem;
use crate::u2::table_walk::translate;

const PAGE: u64 = 4096;

pub fn verify_objects<M: PhysMem>(mem: &M, root: u64, objects: &TrapMemory) -> Result<(), Error> {
    for o in objects.iter() {
        let (first, last) = o.pages();
        let mut va = first;
        loop {
            let leaf = translate(mem, root, va)?;
            if leaf.any_user || !leaf.writable || !leaf.nx {
                return Err(Error::BadPermissions);
            }
            if va == last {
                break;
            }
            va += PAGE;
        }
    }
    Ok(())
}

/// Result of a full check, for reporting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checked {
    pub objects: usize,
    pub pages: u64,
}

pub fn count(objects: &TrapMemory) -> Checked {
    let mut pages = 0;
    for o in objects.iter() {
        let (a, b) = o.pages();
        pages += (b - a) / PAGE + 1;
    }
    Checked { objects: objects.len(), pages }
}
