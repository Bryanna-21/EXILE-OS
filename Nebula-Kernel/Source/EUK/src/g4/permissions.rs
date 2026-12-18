use crate::{address_space::Perms,g4::error::Error};
pub const X:u32=1;pub const W:u32=2;pub const R:u32=4;const MASK:u32=7;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct SegmentPerms{pub read:bool,pub write:bool,pub exec:bool}
impl SegmentPerms{
 pub fn from_flags(f:u32)->Result<Self,Error>{
  if f&!MASK!=0||f&MASK==0{return Err(Error::InvalidFlags)}
  // x86-64 has no independent read-disable bit for ordinary user pages; ELF PF_R=0 does not mean the mapping is unreadable.
  let p=Self{read:true,write:f&W!=0,exec:f&X!=0};p.validate()?;Ok(p)
 }
 pub fn validate(self)->Result<(),Error>{if self.write&&self.exec{return Err(Error::WritableExecutable)}if !self.read{return Err(Error::InvalidFlags)}Ok(())}
 pub const fn page(self)->Perms{Perms{read:true,write:self.write,exec:self.exec,user:true}}
}
