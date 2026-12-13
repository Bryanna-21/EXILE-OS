//! K3 IPC facade over the existing B3 lifecycle and D6 transfer/wait machinery.
pub use crate::b3::process_lifecycle as process_lifecycle;
pub use crate::d6::ipc as capability_ipc;
pub use crate::d6::ipc_endpoint as endpoints;
pub use crate::d6::ipc_message as messages;
pub use crate::d6::ipc_transfer as transfers;
pub use crate::d6::ipc_wait as waits;
