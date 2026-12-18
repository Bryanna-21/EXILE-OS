//! Entry preflight adapter. It does not replace D5's assembly, MSR or per-CPU state.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum EntryError{NotFromUser,BadKernelStack,NonCanonical}
pub fn validate_entry(from_user:bool,kernel_stack_top:u64)->Result<(),EntryError>{
 if !from_user{return Err(EntryError::NotFromUser)}if kernel_stack_top==0||kernel_stack_top%16!=0{return Err(EntryError::BadKernelStack)}if !crate::gdt::is_canonical(kernel_stack_top){return Err(EntryError::NonCanonical)}Ok(())
}
