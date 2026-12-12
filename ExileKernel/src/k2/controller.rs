use crate::k2::error::K2Error;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub enum Controller{Pic,Apic}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Caps{pub mmio_mapped:bool,pub madt_valid:bool,pub pic_available:bool}
pub fn select(c:Caps)->Result<Controller,K2Error>{if c.madt_valid&&c.mmio_mapped{Ok(Controller::Apic)}else if c.pic_available{Ok(Controller::Pic)}else{Err(K2Error::Unsupported)}}