//! Opt-in EUK process virtual-memory runtime integration.
//!
//! These modules compose the existing H1/H2/E3/E4 layers. They are compiled only
//! by the explicit --vm-runtime build and are never called from the default boot path.
pub mod address_space_activation;
pub mod direct_map_backend;
pub mod direct_map_scrubber;
pub mod d5_frame_source;
pub mod frame_ownership;
pub mod smp_activation;
pub mod vm_runtime;

pub use address_space_activation::{RuntimeActivationError, SingleCpuActivation};
pub use direct_map_backend::U2DirectMapBackend;
pub use direct_map_scrubber::U2DirectMapScrubber;
pub use d5_frame_source::{D5FrameAuditError, D5H2FrameAlloc};
pub use frame_ownership::{ProcessFrameError, ProcessFrameSource};
pub use smp_activation::{PerCpuActivation, PerCpuActivationError, PerCpuRootLoader};
pub use vm_runtime::{
    ProcessAddressSpace, U2ProcessAddressSpace, create_process_address_space,
    create_u2_process_address_space, create_u2_process_address_space_with_shootdown,
};
