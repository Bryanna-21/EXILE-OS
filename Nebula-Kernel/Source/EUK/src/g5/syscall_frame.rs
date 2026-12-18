//! Adapter from the existing D5 TrapFrame to its established syscall register convention.
use crate::{frame::TrapFrame,usermode::SyscallArgs};
pub fn decode(frame:&TrapFrame)->SyscallArgs{SyscallArgs::from_frame(frame)}
pub fn store_result(frame:&mut TrapFrame,result:i64){frame.rax=result as u64}
