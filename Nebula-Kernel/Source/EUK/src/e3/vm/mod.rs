//! Bounded x86-64 four-level page-table management.
pub mod audit;
pub mod backend;
pub mod direct_map;
pub mod entry;
pub mod fault;
pub mod frame_source;
pub mod h2_frame_source;
pub mod h2_provider;
pub mod geometry;
pub mod guard;
pub mod huge_page;
pub mod layout;
pub mod map;
pub mod mission_f;
pub mod protect;
pub mod region;
pub mod space;
pub mod table_store;
pub mod tlb;
pub mod translate;
pub mod unmap;
pub mod walk;
pub mod x86_64;
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use audit::AuditReport;
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use geometry::{PAGE_SIZE, PageMode};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use protect::AccessRequest;
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use space::{MapOwnership, PageTableVm, VmConfig, VmCreateError, VmError};
