use crate::g4::{checked,error::Error,segment::LoadSegment};
pub fn file_bytes<'a>(image:&'a[u8],s:&LoadSegment)->Result<&'a[u8],Error>{
 let start=checked::to_usize(s.offset)?;let end=checked::to_usize(checked::end(s.offset,s.filesz).map_err(|_|Error::PopulationRange)?)?;
 image.get(start..end).ok_or(Error::PopulationRange)
}
pub fn validate_all(image:&[u8],segments:&[Option<LoadSegment>])->Result<(),Error>{
 for s in segments.iter().flatten(){let _=file_bytes(image,s)?;if s.filesz>s.memsz{return Err(Error::FileSizeExceedsMemorySize)}}Ok(())
}
