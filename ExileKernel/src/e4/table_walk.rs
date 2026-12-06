//! Raw page-table traversal and census (F4).
//!
//! `trace` and `census` read the tables through the VM's backend and decode every
//! entry with [`Pte`]. They are *independent* of the VM's own bookkeeping, so they
//! can cross-check it: a mismatch means F3's ledger and the real tables disagree.
use super::{
    canonical::AddrError,
    page_table_entry::{Pte, PteError, PteKind},
};
use crate::e3::vm::{
    backend::PageTableMemory,
    frame_source::FrameSource,
    geometry::{self, ENTRIES_PER_TABLE, PageMode},
    space::PageTableVm,
    tlb::TlbInvalidator,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkError {
    Backend,
    Pte(PteError),
    Addr(AddrError),
    /// A table was reachable twice (cycle or aliasing) or links back to the root.
    Aliased,
    /// More tables than the VM's own capacity: the tree is corrupt.
    TooManyTables,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkStep {
    pub level: u8,
    pub table: u64,
    pub index: usize,
    pub kind: PteKind,
}

/// The entries visited for one virtual address, from the root down to the leaf or the
/// first absent entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkTrace {
    steps: [Option<WalkStep>; 4],
    len: usize,
}

impl WalkTrace {
    pub fn steps(&self) -> impl Iterator<Item = &WalkStep> {
        self.steps[..self.len].iter().filter_map(Option::as_ref)
    }
    pub fn step(&self, level: u8) -> Option<&WalkStep> {
        self.steps().find(|s| s.level == level)
    }
    /// The final leaf, if the walk reached one.
    pub fn leaf(&self) -> Option<&WalkStep> {
        self.steps().last().filter(|s| s.kind.is_leaf())
    }
    /// Whether the table that the level-`level` entry points to exists.
    pub fn has_table_below(&self, level: u8) -> bool {
        self.step(level)
            .is_some_and(|s| matches!(s.kind, PteKind::Table { .. }))
    }
}

pub fn trace<F, B, T, const N: usize, const M: usize>(
    vm: &PageTableVm<F, B, T, N, M>,
    va: u64,
) -> Result<WalkTrace, WalkError>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    let ix = geometry::indices(PageMode::FourLevel, va)
        .map_err(|_| WalkError::Addr(AddrError::NonCanonical))?;
    let root = vm.root_physical();
    let mut table = root;
    let mut out = WalkTrace {
        steps: [None; 4],
        len: 0,
    };
    for (level, index) in [(4u8, ix.pml4), (3, ix.pdpt), (2, ix.pd), (1, ix.pt)] {
        let raw = vm
            .backend()
            .read_entry(table, index)
            .map_err(|_| WalkError::Backend)?;
        let kind = Pte::from_raw(raw).decode(level).map_err(WalkError::Pte)?;
        out.steps[out.len] = Some(WalkStep {
            level,
            table,
            index,
            kind,
        });
        out.len += 1;
        match kind {
            PteKind::Absent | PteKind::Leaf4k { .. } | PteKind::Huge2m { .. } => return Ok(out),
            PteKind::Table { phys, .. } => {
                if phys == root {
                    return Err(WalkError::Aliased);
                }
                table = phys;
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Census {
    /// Tables reachable from the root, root included.
    pub tables: usize,
    pub leaves_4k: usize,
    pub leaves_2m: usize,
    /// Non-root tables with no present entry (should be reclaimed).
    pub empty_tables: usize,
}

struct Walker<
    'a,
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    const N: usize,
    const M: usize,
> {
    vm: &'a PageTableVm<F, B, T, N, M>,
    seen: [u64; N],
    seen_len: usize,
    census: Census,
}

impl<F: FrameSource, B: PageTableMemory, T: TlbInvalidator, const N: usize, const M: usize>
    Walker<'_, F, B, T, N, M>
{
    fn visit(&mut self, table: u64, level: u8, is_root: bool) -> Result<(), WalkError> {
        if self.seen[..self.seen_len].contains(&table) {
            return Err(WalkError::Aliased);
        }
        if self.seen_len == N {
            return Err(WalkError::TooManyTables);
        }
        self.seen[self.seen_len] = table;
        self.seen_len += 1;
        self.census.tables += 1;
        let mut present = 0usize;
        for index in 0..ENTRIES_PER_TABLE {
            let raw = self
                .vm
                .backend()
                .read_entry(table, index)
                .map_err(|_| WalkError::Backend)?;
            match Pte::from_raw(raw).decode(level).map_err(WalkError::Pte)? {
                PteKind::Absent => {}
                PteKind::Table { phys, .. } => {
                    present += 1;
                    self.visit(phys, level - 1, false)?;
                }
                PteKind::Leaf4k { .. } => {
                    present += 1;
                    self.census.leaves_4k += 1;
                }
                PteKind::Huge2m { .. } => {
                    present += 1;
                    self.census.leaves_2m += 1;
                }
            }
        }
        if present == 0 && !is_root {
            self.census.empty_tables += 1;
        }
        Ok(())
    }
}

/// Walks every table reachable from the root.
pub fn census<F, B, T, const N: usize, const M: usize>(
    vm: &PageTableVm<F, B, T, N, M>,
) -> Result<Census, WalkError>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    let mut w = Walker {
        vm,
        seen: [0; N],
        seen_len: 0,
        census: Census {
            tables: 0,
            leaves_4k: 0,
            leaves_2m: 0,
            empty_tables: 0,
        },
    };
    w.visit(vm.root_physical(), 4, true)?;
    Ok(w.census)
}
