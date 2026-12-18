//! Adapter contract for the existing D6 capability table; no parallel capability store.
use crate::g5::access_control::{AccessMask, AccessError, ResourceAuthorizer};
pub trait D6CapabilityLookup { fn lookup_owned(&self, owner:u64, handle:u64, rights:u32)->Result<u64, D6LookupError>; }
#[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum D6LookupError { BadHandle, NotOwner, Revoked, Denied, WrongKind }
pub struct D6Authorizer<'a,T: D6CapabilityLookup> { pub table:&'a T }
impl<T:D6CapabilityLookup> ResourceAuthorizer for D6Authorizer<'_,T> {
 fn authorize(&self,owner:u64,handle:u64,need:AccessMask)->Result<u64,AccessError> {
  self.table.lookup_owned(owner,handle,need.0).map_err(|e|match e {D6LookupError::NotOwner=>AccessError::NotOwner,D6LookupError::Denied=>AccessError::Denied,D6LookupError::Revoked=>AccessError::Stale,D6LookupError::BadHandle=>AccessError::Stale,D6LookupError::WrongKind=>AccessError::WrongKind})
 }
}
