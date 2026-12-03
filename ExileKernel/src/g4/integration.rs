use crate::{g4::{entry,error::Error,process_image::{self,ProcessImage}},process::{Limits,ProcHandle,ProcessEnv,ProcessTable},thread::Handle};
pub fn create_process_image<E:ProcessEnv,const P:usize>(t:&mut ProcessTable<P>,e:&mut E,parent:Option<ProcHandle>,limits:Limits,pml4:u64,bytes:&[u8])->Result<ProcessImage,Error>{process_image::spawn(t,e,parent,limits,pml4,bytes)}
pub fn prepare_first_thread<const P:usize>(t:&mut ProcessTable<P>,p:&ProcessImage,h:Handle,arg:u64)->Result<(),Error>{entry::prepare_launch(t,p,h,arg)}
