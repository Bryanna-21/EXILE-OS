//! Process/thread teardown remains owned by D5 and B3.
pub use crate::b3::process_lifecycle::{cleanup_process, collect, fault_exit, thread_exited};
pub use crate::process::{ExitStatus, ProcHandle, ProcessEnv, ProcessTable};
