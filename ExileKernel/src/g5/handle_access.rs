//! Process-local handle validation adapter. The resolver must use the caller's D6 handle table.
use crate::g5::errors::Errno;
pub trait ProcessHandleResolver { fn resolve_for_owner(&self, owner:u64, handle:u32, rights:u32)->Result<u64,Errno>; }
pub fn resolve_handle<R:ProcessHandleResolver>(r:&R, owner:u64, raw:u64, rights:u32)->Result<u64,Errno> {
 let handle=u32::try_from(raw).map_err(|_|Errno::BadHandle)?;
 if handle==0 { return Err(Errno::BadHandle); }
 r.resolve_for_owner(owner,handle,rights)
}
