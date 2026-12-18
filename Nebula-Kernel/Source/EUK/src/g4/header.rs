use crate::g4::{checked as c,error::Error,ident::ElfIdent};
pub const SIZE:usize=64;
pub const PH_SIZE:usize=56;
pub const MAX_PH:usize=32;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Header{
 pub ident:ElfIdent,pub entry:u64,pub phoff:u64,pub shoff:u64,pub flags:u32,
 pub ehsize:u16,pub phentsize:u16,pub phnum:u16,pub shentsize:u16,pub shnum:u16,pub shstrndx:u16,
}
impl Header{
 pub fn parse(b:&[u8])->Result<Self,Error>{
  if b.len()<SIZE{return Err(Error::Truncated)}
  let ident=ElfIdent::parse(b)?;
  if c::read_u16(b,16)?!=2{return Err(Error::UnsupportedType)}
  if c::read_u16(b,18)?!=62{return Err(Error::UnsupportedMachine)}
  if c::read_u32(b,20)?!=1{return Err(Error::UnsupportedIdentVersion)}
  let ehsize=c::read_u16(b,52)?;let phentsize=c::read_u16(b,54)?;let phnum=c::read_u16(b,56)?;
  if ehsize as usize!=SIZE{return Err(Error::BadHeaderSize)}
  if phentsize as usize!=PH_SIZE{return Err(Error::BadProgramHeaderSize)}
  if phnum==0{return Err(Error::NoLoadSegments)}
  if phnum as usize>MAX_PH{return Err(Error::TooManyProgramHeaders)}
  Ok(Self{ident,entry:c::read_u64(b,24)?,phoff:c::read_u64(b,32)?,shoff:c::read_u64(b,40)?,flags:c::read_u32(b,48)?,ehsize,phentsize,phnum,shentsize:c::read_u16(b,58)?,shnum:c::read_u16(b,60)?,shstrndx:c::read_u16(b,62)?})
 }
}
