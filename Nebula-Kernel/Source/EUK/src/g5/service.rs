//! Small kernel-service contract exposed to the syscall dispatcher.
//!
//! This is currently an interface and host-test seam, not a production backend.
//! No production implementation is wired into Kernel, Cluster, D5, or B3 yet.
//! G5 syscalls must not be described as live until a real implementation is connected.
use crate::g5::{errors::Errno,process_identity::ProcessIdentity};
pub trait KernelServices {
 fn process_id(&mut self, caller:ProcessIdentity)->Result<u64,Errno>;
 fn exit_process(&mut self, caller:ProcessIdentity, status:i32)->Result<(),Errno>;
 fn yield_current(&mut self, caller:ProcessIdentity)->Result<(),Errno>;
 fn monotonic_time(&mut self, caller:ProcessIdentity)->Result<u64,Errno>;
 fn close_handle(&mut self, caller:ProcessIdentity, handle:u32)->Result<(),Errno>;
 fn memory_query(&mut self, caller:ProcessIdentity, address:u64)->Result<u64,Errno>;
}
