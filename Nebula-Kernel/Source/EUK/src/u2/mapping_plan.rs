//! Validated mapping plans (U2). Nothing is written to any table here.
//!
//! A `MappingPlan` is the complete, checked description of what the kernel template maps. It
//! rejects, at `add` time: non-canonical or user-half addresses, unaligned or over-wide physical
//! ranges, arithmetic overflow, overlap with an existing mapping, overlap with a guard page,
//! write+execute, user permission, and (for aliases) physical ranges on the deny list.
use super::ranges::{kernel_span, kernel_span_len, page_aligned, pages, SpanSet, PAGE, PHYS_LIMIT};
use super::Error;
use crate::e3::vm::guard::{GuardError, GuardSet};
use crate::page_perms::{PermError, Perms};
use crate::range::PhysRange;
use crate::virt_addr::VirtRange;

pub const PERMS_TEXT: Perms = Perms { read: true, write: false, execute: true, user: false };
pub const PERMS_RODATA: Perms = Perms { read: true, write: false, execute: false, user: false };
pub const PERMS_DATA: Perms = Perms { read: true, write: true, execute: false, user: false };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    Text,
    Rodata,
    Data,
    Stack,
    DirectMap,
}

impl Tag {
    /// Alias mappings must never expose the kernel image's physical frames.
    fn is_alias(self) -> bool {
        matches!(self, Tag::DirectMap)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mapping {
    pub virt: VirtRange,
    pub phys: u64,
    pub perms: Perms,
    pub tag: Tag,
    /// Validated physical extent (`phys .. phys + virt.len()`).
    pub phys_range: PhysRange,
}

pub struct MappingPlan<const N: usize> {
    items: [Option<Mapping>; N],
    len: usize,
    spans: SpanSet<N>,
    guards: GuardSet<8>,
    deny: [Option<PhysRange>; 4],
}

impl<const N: usize> MappingPlan<N> {
    pub const fn new() -> Self {
        Self { items: [None; N], len: 0, spans: SpanSet::new(), guards: GuardSet::new(), deny: [None; 4] }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn iter(&self) -> impl Iterator<Item = Mapping> + '_ {
        self.items[..self.len].iter().flatten().copied()
    }
    /// Guard spans, registered through the existing `e3::vm::guard::GuardSet`.
    pub fn guards(&self) -> impl Iterator<Item = VirtRange> + '_ {
        self.guards.iter().filter_map(|g| kernel_span(g.start, g.end).ok())
    }
    pub fn pages(&self) -> u64 {
        self.iter().map(|m| pages(&m.virt)).sum()
    }

    /// Registers a physical range that alias mappings (direct map) must never cover.
    pub fn deny_alias_of(&mut self, r: PhysRange) -> Result<(), Error> {
        for slot in self.deny.iter_mut() {
            if slot.is_none() {
                *slot = Some(r);
                return Ok(());
            }
        }
        Err(Error::PlanCapacity)
    }

    /// Registers an unmapped guard span. It must not overlap any mapping already planned.
    pub fn add_guard(&mut self, v: VirtRange) -> Result<(), Error> {
        if !page_aligned(v.start().get()) || !page_aligned(v.end().get()) {
            return Err(Error::Unaligned);
        }
        if self.spans.overlaps(&v) {
            return Err(Error::GuardViolation);
        }
        self.guards.reserve(v.start().get(), v.end().get()).map_err(|e| match e {
            GuardError::Capacity => Error::PlanCapacity,
            GuardError::Unaligned => Error::Unaligned,
            GuardError::Empty => Error::Empty,
            GuardError::Overlap | GuardError::NotFound => Error::GuardViolation,
        })
    }

    pub fn add(&mut self, virt_start: u64, len: u64, phys: u64, perms: Perms, tag: Tag) -> Result<(), Error> {
        if len == 0 {
            return Err(Error::Empty);
        }
        if !page_aligned(len) || !page_aligned(phys) {
            return Err(Error::Unaligned);
        }
        let virt = kernel_span_len(virt_start, len).map_err(|e| match e {
            Error::NotKernelHalf => Error::UserHalf,
            other => other,
        })?;
        let phys_end = phys.checked_add(len).ok_or(Error::Overflow)?;
        if phys_end > PHYS_LIMIT {
            return Err(Error::PhysTooWide);
        }
        if perms.user {
            return Err(Error::UserPermission);
        }
        perms.validate().map_err(|e| match e {
            PermError::WriteExecute => Error::WriteExecute,
            PermError::Empty | PermError::ReadUnavailable => Error::NoRead,
            _ => Error::PhysUnsafe,
        })?;
        if self.guards.blocks(virt.start().get(), virt.end().get()) {
            return Err(Error::GuardViolation);
        }
        let phys_range = PhysRange::new(phys, phys_end)?;
        if tag.is_alias() && self.deny.iter().flatten().any(|d| d.overlaps(&phys_range)) {
            return Err(Error::PhysUnsafe);
        }
        if self.len == N {
            return Err(Error::PlanCapacity);
        }
        self.spans.insert(virt)?;
        self.items[self.len] = Some(Mapping { virt, phys, perms, tag, phys_range });
        self.len += 1;
        Ok(())
    }
}

impl<const N: usize> Default for MappingPlan<N> {
    fn default() -> Self {
        Self::new()
    }
}

pub const _PAGE: u64 = PAGE;
