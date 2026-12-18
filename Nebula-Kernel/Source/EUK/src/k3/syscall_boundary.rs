//! Existing D5 syscall ABI and dispatch surface, re-exported for K3 integration.
pub use crate::usermode::{
    apply_outcome, dispatch, encode_result, handle_syscall, FrameDisposition, ReturnPath,
    SyscallArgs, SyscallError, SyscallHost, SyscallOutcome, Sysno, UserMemory,
};
