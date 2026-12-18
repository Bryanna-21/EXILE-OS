use crate::g4::{address::Range,checked,error::Error,permissions::SegmentPerms,program_header::{ProgramHeader,PT_LOAD}};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct LoadSegment{pub offset:u64,pub vaddr:u64,pub filesz:u64,pub memsz:u64,pub align:u64,pub perms:SegmentPerms,pub memory:Range,pub mapped:Range}
impl LoadSegment{
 pub fn from_header(h:ProgramHeader,page:u64)->Result<Self,Error>{
  if h.kind!=PT_LOAD||h.memsz==0{return Err(Error::BadProgramHeader)}
  if h.filesz>h.memsz{return Err(Error::FileSizeExceedsMemorySize)}
  if h.align>1&&(!h.align.is_power_of_two()||h.align>(1<<30)){return Err(Error::BadAlignment)}
  if page==0||!page.is_power_of_two(){return Err(Error::BadAlignment)}
  if h.vaddr%page!=h.offset%page||(h.align>1&&h.vaddr%h.align!=h.offset%h.align){return Err(Error::Congruence)}
  let memory=Range::new(h.vaddr,h.memsz)?;
  let ms=h.vaddr&!(page-1);let me=checked::align_up(memory.end,page)?;
  Ok(Self{offset:h.offset,vaddr:h.vaddr,filesz:h.filesz,memsz:h.memsz,align:h.align,perms:SegmentPerms::from_flags(h.flags)?,memory,mapped:Range{start:ms,end:me}})
 }
}
