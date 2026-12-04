//! G5 user-range adapter; D5 owns the authoritative user virtual-address bounds.
pub use crate::usermode::{USER_END,USER_START};
pub const MAX_USER_COPY:usize=65_536;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum RangeError{Null,Overflow,KernelAddress,TooLarge}
pub const fn canonical(address:u64)->bool{crate::gdt::is_canonical(address)}
pub fn validate_user_range(start:u64,len:usize)->Result<(),RangeError>{
 if len==0{return Ok(())}if start==0{return Err(RangeError::Null)}if len>MAX_USER_COPY{return Err(RangeError::TooLarge)}
 let n=u64::try_from(len).map_err(|_|RangeError::Overflow)?;let end=start.checked_add(n).ok_or(RangeError::Overflow)?;
 if !crate::usermode::user_range_ok(start,n){return Err(RangeError::KernelAddress)}if end>USER_END{return Err(RangeError::KernelAddress)}Ok(())
}
#[cfg(test)]mod tests{use super::*;#[test]fn accepts_user_range(){assert_eq!(validate_user_range(USER_START,8),Ok(()))}#[test]fn rejects_bad_ranges(){assert_eq!(validate_user_range(0,1),Err(RangeError::Null));assert!(validate_user_range(USER_END-1,2).is_err());assert_eq!(validate_user_range(u64::MAX,4),Err(RangeError::Overflow))}#[test]fn zero_length_is_noop(){assert_eq!(validate_user_range(0,0),Ok(()))}}
