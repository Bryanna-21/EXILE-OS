//! Bounded x86-64 4-level page-table walking (U2). Read-only: nothing here writes an entry.
//!
//! Works on any `PhysMem` (the live bootstrap window or a host fixture). Effective permissions
//! are the architectural combination: writable = AND of RW, user = AND of US, no-execute = OR
//! of NX. A present entry with bits 62:52 set, a misaligned or over-wide table address, or a
//! 1 GiB page is reported, never silently accepted.
use super::Error;
use super::ranges::PHYS_LIMIT;
use crate::d5_address_space::PhysMem;
use crate::nebula_memory_contract::{PhysAddr, PhysicalMemory};

pub const P: u64 = 1;
pub const RW: u64 = 1 << 1;
pub const US: u64 = 1 << 2;
pub const PS: u64 = 1 << 7;
pub const NX: u64 = 1 << 63;
pub const ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;
const RESERVED_HIGH: u64 = 0x7FF0_0000_0000_0000; // bits 62:52
pub const ENTRIES: u64 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaf {
    /// Physical address `va` translates to (page base + offset).
    pub phys: u64,
    pub page_base: u64,
    pub page_size: u64,
    pub writable: bool,
    pub user: bool,
    /// True if ANY level had the U/S bit set (stricter than `user`: a stray bit at one level
    /// is a latent user mapping even when another level currently hides it).
    pub any_user: bool,
    pub nx: bool,
}

impl Leaf {
    pub fn executable(&self) -> bool {
        !self.nx
    }
}

pub fn index(va: u64, level: u32) -> u64 {
    (va >> (12 + 9 * level)) & 0x1ff
}

fn check_table(pa: u64) -> Result<(), Error> {
    if pa & 0xfff != 0 || pa >= PHYS_LIMIT {
        return Err(Error::TableCorrupt);
    }
    Ok(())
}

fn check_entry(e: u64) -> Result<(), Error> {
    if e & RESERVED_HIGH != 0 {
        return Err(Error::ReservedBits);
    }
    Ok(())
}

/// Translates `va` through the tables rooted at `root` (a CR3 value without flags).
pub fn translate<M: PhysMem>(mem: &M, root: u64, va: u64) -> Result<Leaf, Error> {
    crate::virt_addr::VirtAddr::new(va)?;
    check_table(root)?;
    let mut table = root;
    let mut writable = true;
    let mut user = true;
    let mut any_user = false;
    let mut nx = false;
    for level in (0..4u32).rev() {
        let e = mem.read_u64(PhysAddr::new(table + 8 * index(va, level))?)?;
        if e & P == 0 {
            return Err(Error::NotMapped);
        }
        check_entry(e)?;
        writable &= e & RW != 0;
        user &= e & US != 0;
        any_user |= e & US != 0;
        nx |= e & NX != 0;
        let next = e & ADDR_MASK;
        let leaf = match level {
            0 => true,
            1 | 2 => e & PS != 0,
            _ => false,
        };
        if level == 3 && e & PS != 0 {
            return Err(Error::TableCorrupt); // PS is reserved in a PML4 entry
        }
        if level == 2 && e & PS != 0 {
            return Err(Error::HugePage); // 1 GiB pages are never created by U2
        }
        if leaf {
            let size: u64 = if level == 0 { 4096 } else { 2 * 1024 * 1024 };
            if next & (size - 1) != 0 {
                return Err(if level == 0 {
                    Error::TableCorrupt
                } else {
                    Error::ReservedBits
                });
            }
            check_table(next)?;
            let off = va & (size - 1);
            return Ok(Leaf {
                phys: next + off,
                page_base: next,
                page_size: size,
                writable,
                user,
                any_user,
                nx,
            });
        }
        check_table(next)?;
        table = next;
    }
    Err(Error::TableCorrupt)
}

fn canonical_va(slot: u64, l3: u64, l2: u64, l1: u64) -> u64 {
    let v = (slot << 39) | (l3 << 30) | (l2 << 21) | (l1 << 12);
    if slot >= 256 {
        v | 0xFFFF_0000_0000_0000
    } else {
        v
    }
}

/// Visits every present leaf (4 KiB or 2 MiB) under PML4 slots `[from, to)`, with the same
/// effective permissions `translate` would return. `budget` bounds the number of entries read,
/// so a corrupted hierarchy cannot make the scan unbounded.
pub fn scan_leaves<M: PhysMem, F: FnMut(u64, &Leaf) -> Result<(), Error>>(
    mem: &M,
    root: u64,
    from: u64,
    to: u64,
    mut budget: u64,
    mut visit: F,
) -> Result<u64, Error> {
    check_table(root)?;
    let mut leaves = 0u64;
    let read = |pa: u64, budget: &mut u64| -> Result<u64, Error> {
        if *budget == 0 {
            return Err(Error::TableCorrupt);
        }
        *budget -= 1;
        Ok(mem.read_u64(PhysAddr::new(pa)?)?)
    };
    for s in from..to {
        let e4 = read(root + 8 * s, &mut budget)?;
        if e4 & P == 0 {
            continue;
        }
        check_entry(e4)?;
        if e4 & PS != 0 {
            return Err(Error::TableCorrupt);
        }
        let t3 = e4 & ADDR_MASK;
        check_table(t3)?;
        for i3 in 0..ENTRIES {
            let e3 = read(t3 + 8 * i3, &mut budget)?;
            if e3 & P == 0 {
                continue;
            }
            check_entry(e3)?;
            if e3 & PS != 0 {
                return Err(Error::HugePage);
            }
            let t2 = e3 & ADDR_MASK;
            check_table(t2)?;
            for i2 in 0..ENTRIES {
                let e2 = read(t2 + 8 * i2, &mut budget)?;
                if e2 & P == 0 {
                    continue;
                }
                check_entry(e2)?;
                let w2 = (e4 & e3 & e2) & RW != 0;
                let u2 = (e4 & e3 & e2) & US != 0;
                let au2 = (e4 | e3 | e2) & US != 0;
                let nx2 = (e4 | e3 | e2) & NX != 0;
                if e2 & PS != 0 {
                    let base = e2 & ADDR_MASK;
                    if base & (2 * 1024 * 1024 - 1) != 0 {
                        return Err(Error::ReservedBits);
                    }
                    let leaf = Leaf {
                        phys: base,
                        page_base: base,
                        page_size: 2 * 1024 * 1024,
                        writable: w2,
                        user: u2,
                        any_user: au2,
                        nx: nx2,
                    };
                    visit(canonical_va(s, i3, i2, 0), &leaf)?;
                    leaves += 1;
                    continue;
                }
                let t1 = e2 & ADDR_MASK;
                check_table(t1)?;
                for i1 in 0..ENTRIES {
                    let e1 = read(t1 + 8 * i1, &mut budget)?;
                    if e1 & P == 0 {
                        continue;
                    }
                    check_entry(e1)?;
                    let base = e1 & ADDR_MASK;
                    check_table(base)?;
                    let leaf = Leaf {
                        phys: base,
                        page_base: base,
                        page_size: 4096,
                        writable: w2 && e1 & RW != 0,
                        user: u2 && e1 & US != 0,
                        any_user: au2 || e1 & US != 0,
                        nx: nx2 || e1 & NX != 0,
                    };
                    visit(canonical_va(s, i3, i2, i1), &leaf)?;
                    leaves += 1;
                }
            }
        }
    }
    Ok(leaves)
}
