use crate::{address_space::PAGE,g4::{address::Range,checked,error::Error,parser::ParsedElf,policy,program_header::*,segment::LoadSegment}};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Tls{pub vaddr:u64,pub offset:u64,pub filesz:u64,pub memsz:u64,pub align:u64}
#[derive(Debug,Clone,Copy)]
pub struct Validated{pub entry:u64,pub segments:[Option<LoadSegment>;policy::MAX_SEGMENTS],pub count:usize,pub tls:Option<Tls>,pub image_start:u64,pub image_end:u64}
pub fn validate(p:&ParsedElf,file_len:usize)->Result<Validated,Error>{
 let mut v=Validated{entry:p.header.entry,segments:[None;policy::MAX_SEGMENTS],count:0,tls:None,image_start:u64::MAX,image_end:0};
 for h in p.phdrs[..p.count].iter().flatten().copied(){
  policy::header(h)?;
  match h.kind{
   PT_LOAD=>{
    if v.count==policy::MAX_SEGMENTS{return Err(Error::TooManyLoadSegments)}
    if checked::end(h.offset,h.filesz).map_err(|_|Error::FileRange)?>file_len as u64{return Err(Error::FileRange)}
    let s=LoadSegment::from_header(h,PAGE)?;policy::user_range(s.mapped.start,s.mapped.end)?;
    if v.segments.iter().flatten().any(|old|s.mapped.overlaps(old.mapped)){return Err(Error::SegmentOverlap)}
    v.image_start=v.image_start.min(s.memory.start);v.image_end=v.image_end.max(s.memory.end);
    v.segments[v.count]=Some(s);v.count+=1;
   }
   PT_TLS=>{
    if v.tls.is_some()||h.filesz>h.memsz{return Err(Error::InvalidTls)}
    if h.align>1&&(!h.align.is_power_of_two()||h.align>(1<<30)||h.vaddr%h.align!=h.offset%h.align){return Err(Error::InvalidTls)}
    if checked::end(h.offset,h.filesz).map_err(|_|Error::FileRange)?>file_len as u64{return Err(Error::FileRange)}
    let _=Range::new(h.vaddr,h.memsz).map_err(|_|Error::InvalidTls)?;
    v.tls=Some(Tls{vaddr:h.vaddr,offset:h.offset,filesz:h.filesz,memsz:h.memsz,align:h.align});
   }
   PT_NULL|PT_NOTE|PT_PHDR|PT_GNU_EH_FRAME|PT_GNU_RELRO|PT_GNU_STACK=>{},
   _=>return Err(Error::UnsupportedProgramHeader),
  }
 }
 if v.count==0{return Err(Error::NoLoadSegments)}
 if !v.segments.iter().flatten().any(|s|s.perms.exec&&s.memory.contains(v.entry)){return Err(Error::InvalidEntry)}
 if let Some(t)=v.tls{
  let end=checked::end(t.vaddr,t.memsz).map_err(|_|Error::InvalidTls)?;
  let file_end=checked::end(t.offset,t.filesz).map_err(|_|Error::InvalidTls)?;
  let backed=v.segments.iter().flatten().any(|s|{
   let seg_file_end=s.offset.checked_add(s.filesz);
   t.vaddr>=s.memory.start && end<=s.memory.end
    && t.offset>=s.offset && seg_file_end.is_some_and(|limit|file_end<=limit)
    && t.vaddr.checked_sub(s.vaddr)==t.offset.checked_sub(s.offset)
  });
  if !backed{return Err(Error::InvalidTls)}
 }
 Ok(v)
}
