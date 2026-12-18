use crate::{address_space::{AddressSpace,FrameAlloc,PhysMem},g4::{error::Error,image::ExecutableImage,load_plan,mapping,populate}};
pub fn load<M:PhysMem+?Sized,A:FrameAlloc+?Sized>(image:&[u8],space:&mut AddressSpace,mem:&mut M,frames:&mut A)->Result<ExecutableImage,Error>{
 let p=load_plan::build(image)?;let journal=mapping::preflight(space,&p)?;populate::validate_all(image,&p.segments)?;
 // D5 owns the actual page-table mutation, zeroed frame allocation, segment copy and rollback.
 let loaded=crate::elf::load(image,space,mem,frames)?;
 if loaded.entry!=p.entry||loaded.segments!=p.count||loaded.image_end!=p.image_end{
  for start in journal.reverse(){
   if space.unmap_region(mem,frames,start).is_err(){return Err(Error::RollbackFailed)}
  }
  return Err(Error::UpstreamElf(crate::elf::Error::BadEntry))
 }
 Ok(ExecutableImage::from_loaded(loaded,&p))
}
