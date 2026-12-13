//! Opt-in EUK process virtual-memory runtime integration.
//!
//! These modules compose the existing H1/H2/E3/E4 layers. They are compiled only
//! by the explicit --vm-runtime build and are never called from the default boot path.
pub mod address_space_activation;
pub mod frame_ownership;
pub mod smp_activation;
pub mod vm_runtime;

pub use address_space_activation::{RuntimeActivationError, SingleCpuActivation};
pub use frame_ownership::{ProcessFrameError, ProcessFrameSource};
pub use smp_activation::{SmpActivation, SmpActivationError};
pub use vm_runtime::{ProcessAddressSpace, create_process_address_space};
