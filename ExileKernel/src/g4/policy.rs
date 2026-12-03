use crate::{address_space::{PAGE,USER_END,USER_START},elf::STACK_BASE,g4::{error::Error,program_header::{ProgramHeader,PT_DYNAMIC,PT_GNU_STACK,PT_INTERP}}};
pub const MAX_SEGMENTS:usize=16;pub const MAX_IMAGE_PAGES:u64=1<<18;
pub fn header(h:ProgramHeader)->Result<(),Error>{
 if h.kind==PT_INTERP||h.kind==PT_DYNAMIC{return Err(Error::UnsupportedProgramHeader)}
 if h.kind==PT_GNU_STACK&&h.flags&1!=0{return Err(Error::ExecutableStack)}
 Ok(())
}
pub fn user_range(start:u64,end:u64)->Result<(),Error>{
 let guard=STACK_BASE.checked_sub(PAGE).ok_or(Error::AddressOverflow)?;
 if start<USER_START||end<=start||end>USER_END||end>guard{return Err(Error::AddressOutOfRange)}Ok(())
}
