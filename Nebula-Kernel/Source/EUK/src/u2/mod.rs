//! Mission U2: high-half kernel mapping and safe address-space activation.
//! SPDX-License-Identifier: Apache-2.0
//!
//! U2 builds REAL x86-64 4-level page tables for the kernel and switches CR3 to them, so the
//! kernel no longer depends on the bootstrap tables in `entry.S`. It reuses (and never
//! re-implements) the existing foundations:
//!   * `virt_addr` canonical addresses and `VirtRange`,
//!   * `range::PhysRange` and checked alignment helpers,
//!   * `page_perms::x86_64_pte` leaf encoding and its W^X policy,
//!   * D5 `address_space::{PhysMem, FrameAlloc}` as the physical-access and frame interfaces,
//!   * `frame_alloc::FrameAllocator` as the only owner of physical frames.
//!
//! Module map (one responsibility each):
//!   layout / ranges / segments       address plan: constants, checked spans, linker discovery
//!   table_walk / boot_tables         read-only inspection of live or built tables
//!   table_allocator / mapping_*      frame ownership, validated plans, transactional install
//!   kernel_template / direct_map / stack_map / guard_pages   what gets mapped
//!   cr3 / tlb / transition / verification   activation, invalidation, post-switch proof
//!   boot_adapter                     the only module that touches kernel boot state
//!
//! Scope limits (also in docs/U2_HIGH_HALF.md): single CPU only (SMP switching is refused, not
//! claimed), Multiboot only (UEFI is not high-half), and the transitional low identity window is
//! kept explicitly and is NOT part of the shared kernel template.
#![allow(dead_code)]

pub mod boot_adapter;
pub mod boot_tables;
pub mod cr3;
pub mod direct_map;
pub mod guard_pages;
pub mod kernel_template;
pub mod layout;
pub mod mapping_apply;
pub mod mapping_plan;
pub mod mapping_transaction;
#[cfg(test)]
pub mod mock;
pub mod ranges;
pub mod segments;
pub mod stack_map;
pub mod table_allocator;
pub mod table_walk;
pub mod tlb;
pub mod transition;
pub mod verification;
#[cfg(test)]
mod tests;

/// Every U2 failure. Operations fail closed: a returned error means the live address space was
/// not changed (the transition's own rollback restores the previous CR3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NonCanonical,
    Overflow,
    Empty,
    Inverted,
    Unaligned,
    PhysTooWide,
    NotKernelHalf,
    UserHalf,
    LayoutOverlap,
    LayoutOrder,
    SegmentOrder,
    SegmentUnaligned,
    SegmentOutsideImage,
    SegmentPhysMismatch,
    GuardMissing,
    StackTooSmall,
    PlanOverlap,
    PlanCapacity,
    WriteExecute,
    UserPermission,
    NoRead,
    GuardViolation,
    PhysUnsafe,
    OutOfFrames,
    PhysAccess,
    TableCorrupt,
    HugePage,
    AlreadyMapped,
    NotMapped,
    ReservedBits,
    JournalFull,
    BadCr3,
    NoNx,
    InterruptsEnabled,
    Multiprocessor,
    ActiveCr3Mismatch,
    CodeNotMapped,
    StackNotMapped,
    Mismatch,
    PermissionViolation,
    GuardMapped,
    BootTablesInvalid,
    TlbFailure,
}

impl Error {
    /// Stable text used in serial diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Error::NonCanonical => "non-canonical address",
            Error::Overflow => "arithmetic overflow",
            Error::Empty => "empty range",
            Error::Inverted => "inverted range",
            Error::Unaligned => "unaligned address",
            Error::PhysTooWide => "physical address too wide",
            Error::NotKernelHalf => "address not in kernel half",
            Error::UserHalf => "kernel mapping in user half",
            Error::LayoutOverlap => "layout regions overlap",
            Error::LayoutOrder => "layout regions out of order",
            Error::SegmentOrder => "kernel segments out of order",
            Error::SegmentUnaligned => "kernel segment not page aligned",
            Error::SegmentOutsideImage => "kernel segment outside image window",
            Error::SegmentPhysMismatch => "kernel segment physical mismatch",
            Error::GuardMissing => "stack guard page missing",
            Error::StackTooSmall => "kernel stack too small",
            Error::PlanOverlap => "mapping overlap",
            Error::PlanCapacity => "mapping plan capacity",
            Error::WriteExecute => "write+execute mapping",
            Error::UserPermission => "user permission in kernel mapping",
            Error::NoRead => "unreadable mapping",
            Error::GuardViolation => "mapping overlaps guard page",
            Error::PhysUnsafe => "physical range not safe to map",
            Error::OutOfFrames => "out of page-table frames",
            Error::PhysAccess => "physical memory access failed",
            Error::TableCorrupt => "page table corrupt",
            Error::HugePage => "unexpected huge page",
            Error::AlreadyMapped => "already mapped",
            Error::NotMapped => "not mapped",
            Error::ReservedBits => "reserved page-table bits set",
            Error::JournalFull => "transaction journal full",
            Error::BadCr3 => "invalid CR3 value",
            Error::NoNx => "NX not enabled",
            Error::InterruptsEnabled => "interrupts enabled",
            Error::Multiprocessor => "more than one CPU online",
            Error::ActiveCr3Mismatch => "active CR3 is not the expected table",
            Error::CodeNotMapped => "executing code not mapped identically",
            Error::StackNotMapped => "stack not mapped identically",
            Error::Mismatch => "mapping differs from plan",
            Error::PermissionViolation => "permission violation",
            Error::GuardMapped => "guard page is mapped",
            Error::BootTablesInvalid => "bootstrap tables invalid",
            Error::TlbFailure => "TLB invalidation failed",
        }
    }
}

impl From<crate::nebula_memory_contract::MemoryError> for Error {
    fn from(error: crate::nebula_memory_contract::MemoryError) -> Self {
        use crate::nebula_memory_contract::MemoryError as M;
        match error {
            M::Misaligned => Error::Unaligned,
            M::AddressOutOfRange => Error::PhysTooWide,
            M::AddressOverflow => Error::Overflow,
            M::OutOfFrames => Error::OutOfFrames,
            M::MappingExists => Error::AlreadyMapped,
            M::NotMapped => Error::NotMapped,
            M::WriteExecuteViolation => Error::WriteExecute,
            _ => Error::PhysAccess,
        }
    }
}

impl From<crate::virt_addr::VirtError> for Error {
    fn from(e: crate::virt_addr::VirtError) -> Self {
        use crate::virt_addr::VirtError as V;
        match e {
            V::NonCanonical => Error::NonCanonical,
            V::Empty => Error::Empty,
            V::Inverted => Error::Inverted,
            V::Overflow => Error::Overflow,
        }
    }
}

impl From<crate::range::RangeError> for Error {
    fn from(e: crate::range::RangeError) -> Self {
        use crate::range::RangeError as R;
        match e {
            R::Empty => Error::Empty,
            R::Inverted => Error::Inverted,
            R::Overflow => Error::Overflow,
            R::BadAlignment => Error::Unaligned,
        }
    }
}

impl From<crate::d5_address_space::MemError> for Error {
    fn from(_: crate::d5_address_space::MemError) -> Self {
        Error::PhysAccess
    }
}
