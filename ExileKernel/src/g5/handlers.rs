//! Kernel implementations for the small G5 extension syscall surface.
use crate::g5::{abi::ABI_VERSION,arguments::SyscallArgs,errors::Errno,numbers,process_identity::ProcessIdentity,service::KernelServices};

pub fn clock_get(s:&mut dyn KernelServices,p:ProcessIdentity,_:&SyscallArgs)->Result<u64,Errno>{s.monotonic_time(p)}
pub fn abi_version(_s:&mut dyn KernelServices,_p:ProcessIdentity,_a:&SyscallArgs)->Result<u64,Errno>{Ok(ABI_VERSION as u64)}
pub fn handle_close(s:&mut dyn KernelServices,p:ProcessIdentity,a:&SyscallArgs)->Result<u64,Errno>{let raw=a.values[0];let h=u32::try_from(raw).map_err(|_|Errno::BadHandle)?;if h==0{return Err(Errno::BadHandle)}s.close_handle(p,h)?;Ok(0)}
pub fn vm_query(s:&mut dyn KernelServices,p:ProcessIdentity,a:&SyscallArgs)->Result<u64,Errno>{let address=a.values[0];if address==0{return Err(Errno::Fault)}s.memory_query(p,address)}
pub fn register<const N:usize>(r:&mut crate::g5::syscall_registry::Registry<N>)->Result<(),Errno>{
 r.register(numbers::SYS_CLOCK_GET,clock_get)?;
 r.register(numbers::SYS_ABI_VERSION,abi_version)?;
 r.register(numbers::SYS_HANDLE_CLOSE,handle_close)?;
 r.register(numbers::SYS_VM_QUERY,vm_query)?;
 Ok(())
}
