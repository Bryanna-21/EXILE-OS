use crate::g4::{checked as c,error::Error};
pub const PT_NULL:u32=0;pub const PT_LOAD:u32=1;pub const PT_DYNAMIC:u32=2;pub const PT_INTERP:u32=3;
pub const PT_NOTE:u32=4;pub const PT_PHDR:u32=6;pub const PT_TLS:u32=7;
pub const PT_GNU_EH_FRAME:u32=0x6474_e550;pub const PT_GNU_STACK:u32=0x6474_e551;pub const PT_GNU_RELRO:u32=0x6474_e552;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct ProgramHeader{pub kind:u32,pub flags:u32,pub offset:u64,pub vaddr:u64,pub paddr:u64,pub filesz:u64,pub memsz:u64,pub align:u64}
impl ProgramHeader{
 pub fn parse(b:&[u8],o:usize)->Result<Self,Error>{
  let e=o.checked_add(56).ok_or(Error::ProgramHeaderTableOutOfBounds)?;
  b.get(o..e).ok_or(Error::ProgramHeaderTableOutOfBounds)?;
  Ok(Self{kind:c::read_u32(b,o)?,flags:c::read_u32(b,o+4)?,offset:c::read_u64(b,o+8)?,vaddr:c::read_u64(b,o+16)?,paddr:c::read_u64(b,o+24)?,filesz:c::read_u64(b,o+32)?,memsz:c::read_u64(b,o+40)?,align:c::read_u64(b,o+48)?})
 }
}
