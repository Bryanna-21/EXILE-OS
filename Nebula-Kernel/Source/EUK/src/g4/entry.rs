use crate::{g4::{error::Error,process_image::ProcessImage},process::ProcessTable,thread::Handle};
/// Prepare D5's first-entry TrapFrame. This does not schedule, switch CR3 or execute Ring 3.
pub fn prepare_launch<const P:usize>(table:&mut ProcessTable<P>,p:&ProcessImage,thread:Handle,arg:u64)->Result<(),Error>{
 table.prepare_launch(p.process,thread,&p.image.loaded,arg)?;Ok(())
}
