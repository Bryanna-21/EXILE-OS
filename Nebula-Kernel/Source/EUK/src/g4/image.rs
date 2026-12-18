use crate::{elf::LoadedImage,g4::load_plan::LoadPlan};
#[derive(Debug,Clone,Copy)]
pub struct ExecutableImage{pub loaded:LoadedImage,pub image_start:u64,pub image_end:u64,pub mapped_pages:u64,pub load_segments:usize}
impl ExecutableImage{pub const fn from_loaded(loaded:LoadedImage,p:&LoadPlan)->Self{Self{loaded,image_start:p.image_start,image_end:p.image_end,mapped_pages:p.mapped_pages,load_segments:p.count}}}
