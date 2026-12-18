//! D6-compatible authorization vocabulary. Bit positions match D6 capability Rights.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub struct AccessMask(pub u32);
impl AccessMask{
 pub const NONE:Self=Self(0);pub const SEND:Self=Self(1<<0);pub const RECV:Self=Self(1<<1);pub const DERIVE:Self=Self(1<<2);pub const TRANSFER:Self=Self(1<<3);pub const CONNECT:Self=Self(1<<4);pub const ACCEPT:Self=Self(1<<5);pub const CANCEL:Self=Self(1<<6);pub const REVOKE:Self=Self(1<<7);pub const REGISTER:Self=Self(1<<8);pub const LOOKUP:Self=Self(1<<9);pub const DESTROY:Self=Self(1<<10);
 pub const fn contains(self,required:Self)->bool{self.0&required.0==required.0}
 pub const fn is_subset_of(self,other:Self)->bool{self.0&!other.0==0}
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum AccessError{NotOwner,Denied,Stale,WrongKind}
pub trait ResourceAuthorizer{fn authorize(&self,owner:u64,handle:u64,required:AccessMask)->Result<u64,AccessError>; }
pub fn require<A:ResourceAuthorizer>(auth:&A,owner:u64,handle:u64,need:AccessMask)->Result<u64,AccessError>{auth.authorize(owner,handle,need)}
