//! E3 virtual-memory foundation. Not wired into the boot path.
pub mod vm;
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use vm::{PageTableVm, VmConfig, VmCreateError, VmError};
