//! G5 IPC preflight against limits and authority supplied by the existing B3/D6 service.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub struct IpcLimits{pub max_payload:usize,pub max_transfers:usize}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum IpcPolicyError{EmptyEndpoint,TooLarge,TooManyTransfers,Unauthorized}
pub trait IpcEndpointAuthorizer{fn can_send(&self,owner:u64,endpoint:u64)->bool;fn can_receive(&self,owner:u64,endpoint:u64)->bool;}
pub fn validate_send<A:IpcEndpointAuthorizer>(a:&A,limits:IpcLimits,owner:u64,endpoint:u64,payload:usize,transfers:usize)->Result<(),IpcPolicyError>{if endpoint==0{return Err(IpcPolicyError::EmptyEndpoint)}if payload>limits.max_payload{return Err(IpcPolicyError::TooLarge)}if transfers>limits.max_transfers{return Err(IpcPolicyError::TooManyTransfers)}if !a.can_send(owner,endpoint){return Err(IpcPolicyError::Unauthorized)}Ok(())}
pub fn validate_receive<A:IpcEndpointAuthorizer>(a:&A,owner:u64,endpoint:u64)->Result<(),IpcPolicyError>{if endpoint==0{return Err(IpcPolicyError::EmptyEndpoint)}if !a.can_receive(owner,endpoint){return Err(IpcPolicyError::Unauthorized)}Ok(())}
