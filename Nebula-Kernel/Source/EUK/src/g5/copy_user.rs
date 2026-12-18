//! Bounded wrappers around D5's address-space-aware UserMemory implementation.
use crate::g5::user_range::{validate_user_range,RangeError,MAX_USER_COPY};
use crate::usermode::{SyscallError,UserMemory};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum CopyError{Range(RangeError),Fault,TooLarge}
impl From<SyscallError> for CopyError{fn from(_:SyscallError)->Self{Self::Fault}}
pub fn copy_from_user<M:UserMemory>(memory:&M,address:u64,output:&mut[u8])->Result<(),CopyError>{
 if output.len()>MAX_USER_COPY{return Err(CopyError::TooLarge)}validate_user_range(address,output.len()).map_err(CopyError::Range)?;
 memory.check(address,output.len() as u64,false)?;memory.copy_from_user(address,output).map_err(Into::into)
}
pub fn copy_to_user<M:UserMemory>(memory:&mut M,address:u64,input:&[u8])->Result<(),CopyError>{
 if input.len()>MAX_USER_COPY{return Err(CopyError::TooLarge)}validate_user_range(address,input.len()).map_err(CopyError::Range)?;
 memory.check(address,input.len() as u64,true)?;memory.copy_to_user(address,input).map_err(Into::into)
}
