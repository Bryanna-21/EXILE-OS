use crate::g4::{checked as c,error::Error,header::{Header,MAX_PH,PH_SIZE},program_header::ProgramHeader};
#[derive(Debug,Clone,Copy)]
pub struct ParsedElf{pub header:Header,pub phdrs:[Option<ProgramHeader>;MAX_PH],pub count:usize}
pub fn parse(b:&[u8])->Result<ParsedElf,Error>{
 let h=Header::parse(b)?;
 let len=(h.phnum as u64).checked_mul(h.phentsize as u64).ok_or(Error::ProgramHeaderTableOutOfBounds)?;
 let end=c::end(h.phoff,len).map_err(|_|Error::ProgramHeaderTableOutOfBounds)?;
 if h.phoff<h.ehsize as u64||end>b.len() as u64{return Err(Error::ProgramHeaderTableOutOfBounds)}
 let start=c::to_usize(h.phoff)?;
 let mut out=ParsedElf{header:h,phdrs:[None;MAX_PH],count:h.phnum as usize};
 for i in 0..out.count{
  let o=start.checked_add(i.checked_mul(PH_SIZE).ok_or(Error::ProgramHeaderTableOutOfBounds)?).ok_or(Error::ProgramHeaderTableOutOfBounds)?;
  out.phdrs[i]=Some(ProgramHeader::parse(b,o)?);
 }
 Ok(out)
}
