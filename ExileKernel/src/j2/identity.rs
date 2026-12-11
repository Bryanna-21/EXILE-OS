use crate::{e2::device_id::DeviceId,j1::{generation::InterruptId,identity::HolderId}};
use super::types::BindingId;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct BindingOwner { pub binding:BindingId,pub lease_registry_tag:u32,pub lease:InterruptId,pub device:DeviceId,pub holder:HolderId }
