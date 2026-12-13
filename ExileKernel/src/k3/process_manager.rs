//! K3 process-manager facade; D5 remains the authoritative implementation.
pub use crate::process::{
    ExitStatus, Launch, Limits, Pid, ProcHandle, ProcState, ProcessEnv, ProcessTable,
    SwitchContext, Usage,
};
