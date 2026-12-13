//! F4: advanced virtual-memory and address-space management.
//!
//! F4 is a policy and bookkeeping layer *on top of* the F3 `PageTableVm`: it owns no
//! page tables of its own and has no second mapping implementation. Every page-table
//! change is delegated to `e3::vm` (map, unmap, protect, huge pages, audit, recovery),
//! so F3's transactional rollback and ownership rules stay the single source of truth.
//!
//! Nothing in this module is called from the default boot path or loads CR3.
//! [`activation`] defines the interface and validation for address-space switches;
//! its shipped implementation remains a host model. Under the explicit `euk_smp`
//! configuration, E4 can delegate remote TLB invalidations to the existing C5 IPI
//! subsystem, but process-root activation remains gated on separate hardware validation.
#![allow(dead_code)]

pub mod activation;
pub mod address_space;
pub mod canonical;
pub mod fault;
pub mod fault_context;
pub mod generation;
pub mod guard;
pub mod identity;
pub mod lifecycle;
pub mod mapping;
pub mod page_table;
pub mod page_table_entry;
pub mod permissions;
pub mod protection;
pub mod reclaim;
pub mod region;
pub mod region_ops;
pub mod region_policy;
pub mod region_tree;
pub mod scrub;
pub mod table_allocator;
pub mod table_walk;
pub mod tlb;
pub mod tlb_generation;
pub mod unmapping;

// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use canonical::{AddrError, Half, VaRange};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use generation::{Epoch, Generation, GenerationError};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use identity::{HandleError, SpaceHandle, SpaceTable};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use lifecycle::{Lifecycle, LifecycleError, LifecycleState};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use permissions::{Access, Protection, ProtectionError};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use region::{Backing, Region, RegionError, RegionId, RegionKind};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use region_policy::{PolicyError, RegionPolicy};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use region_tree::RegionMap;

/// Maximum CPUs tracked for per-CPU TLB state. Matches the size of the activation
/// bitmaps; raising it is a deliberate, reviewed change.
pub const MAX_CPUS: usize = 8;

use crate::e3::vm::space::VmError;

/// Every F4 failure. Variants wrap the error of the layer that produced them so no
/// information is lost and nothing is flattened into a generic failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E4Error {
    Addr(AddrError),
    Protection(ProtectionError),
    Policy(PolicyError),
    Region(RegionError),
    Lifecycle(LifecycleError),
    Handle(HandleError),
    Vm(VmError),
    Quota(table_allocator::QuotaError),
    Walk(table_walk::WalkError),
    Tlb(tlb_generation::TlbGenError),
    Generation(GenerationError),
    Activation(activation::ActivationError),
    Fault(fault_context::FaultContextError),
    /// Zeroing a data frame failed; the frame was not mapped.
    Scrub,
    /// The space is degraded: a rollback failed. Run `recover` and `reclaim`.
    Degraded,
    /// F3 reports cleanup owed; run `recover`.
    RecoveryRequired,
    /// Region metadata and page tables disagree.
    Inconsistent(&'static str),
    Config(&'static str),
    /// A 2 MiB mapping would be cut by the operation; splitting is not offered by F4.
    HugeBoundary,
}

macro_rules! from_error {
    ($($ty:ty => $variant:ident),* $(,)?) => {
        $(impl From<$ty> for E4Error {
            fn from(e: $ty) -> Self { Self::$variant(e) }
        })*
    };
}

from_error! {
    AddrError => Addr,
    ProtectionError => Protection,
    PolicyError => Policy,
    RegionError => Region,
    LifecycleError => Lifecycle,
    HandleError => Handle,
    VmError => Vm,
    table_allocator::QuotaError => Quota,
    table_walk::WalkError => Walk,
    tlb_generation::TlbGenError => Tlb,
    GenerationError => Generation,
    activation::ActivationError => Activation,
    fault_context::FaultContextError => Fault,
}

// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use address_space::{AddressSpace, CreateFailure, DestroyReport, Leftovers};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use mapping::NewRegion;
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use scrub::{FrameScrubber, ScrubError, WindowScrubber};

#[cfg(test)]
mod tests;
