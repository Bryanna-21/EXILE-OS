use crate::{address_space::PAGE,g4::{error::Error,parser,policy,segment::LoadSegment,validation::{self,Tls}}};
#[derive(Debug,Clone,Copy)]
pub struct LoadPlan{pub entry:u64,pub segments:[Option<LoadSegment>;policy::MAX_SEGMENTS],pub count:usize,pub tls:Option<Tls>,pub image_start:u64,pub image_end:u64,pub mapped_pages:u64}
pub fn build(image:&[u8])->Result<LoadPlan,Error>{
 let parsed=parser::parse(image)?;let v=validation::validate(&parsed,image.len())?;
 let mut pages=crate::elf::STACK_PAGES;
 for s in v.segments.iter().flatten(){pages=pages.checked_add((s.mapped.end-s.mapped.start)/PAGE).ok_or(Error::AddressOverflow)?}
 if pages>policy::MAX_IMAGE_PAGES{return Err(Error::MappingCapacity)}
 Ok(LoadPlan{entry:v.entry,segments:v.segments,count:v.count,tls:v.tls,image_start:v.image_start,image_end:v.image_end,mapped_pages:pages})
}
