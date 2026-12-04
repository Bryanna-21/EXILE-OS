//! Capability transfer preflight; the existing D6 table performs the actual atomic transfer.
use crate::g5::{access_control::AccessMask,errors::Errno,process_identity::ProcessIdentity};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum TransferError{BadTarget,MissingTransferRight,WouldEscalate,BackendDenied}
pub trait TransferAuthority{
 fn source_rights(&self,owner:ProcessIdentity,handle:u64)->Result<AccessMask,Errno>;
 fn target_accepts(&self,target:ProcessIdentity)->bool;
}
pub fn preflight<A:TransferAuthority>(a:&A,source:ProcessIdentity,handle:u64,target:ProcessIdentity,requested:AccessMask)->Result<(),TransferError>{
 if handle==0||!a.target_accepts(target){return Err(TransferError::BadTarget)}
 let held=a.source_rights(source,handle).map_err(|_|TransferError::BackendDenied)?;
 if !held.contains(AccessMask::TRANSFER){return Err(TransferError::MissingTransferRight)}
 if !requested.is_subset_of(held){return Err(TransferError::WouldEscalate)}Ok(())
}
