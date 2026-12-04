//! Bounded NUL-terminated string copying through D5's validated user-memory API.
use crate::g5::copy_user::{copy_from_user,CopyError};use crate::usermode::UserMemory;
pub fn copy_c_string<M:UserMemory>(memory:&M,address:u64,output:&mut[u8])->Result<usize,CopyError>{
 if output.is_empty(){return Err(CopyError::TooLarge)}for(i,byte)in output.iter_mut().enumerate(){let at=address.checked_add(i as u64).ok_or(CopyError::Range(crate::g5::user_range::RangeError::Overflow))?;copy_from_user(memory,at,core::slice::from_mut(byte))?;if *byte==0{return Ok(i)}}Err(CopyError::TooLarge)
}
