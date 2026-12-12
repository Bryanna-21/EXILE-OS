use super::{error::{Error,Result},service::ServiceIdentity};
pub const SERVICE_CAPACITY:usize=32;
#[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct ServiceRegistry{entries:[Option<ServiceIdentity>;SERVICE_CAPACITY],len:usize,locked:bool}
impl ServiceRegistry{
 pub const fn new()->Self{Self{entries:[None;SERVICE_CAPACITY],len:0,locked:false}}
 pub fn register(&mut self,s:ServiceIdentity)->Result<()>{if self.locked{return Err(Error::ServiceNotRegistered)}if self.entries[..self.len].iter().flatten().any(|x|x.service_id==s.service_id){return Err(Error::DuplicateIdentity)}if self.len==SERVICE_CAPACITY{return Err(Error::TableFull)}self.entries[self.len]=Some(s);self.len+=1;Ok(())}
 pub fn lock(&mut self){self.locked=true}
 pub fn resolve(&self,id:u32,g:u32)->Result<ServiceIdentity>{self.entries[..self.len].iter().flatten().find(|s|s.service_id==id&&s.generation==g).copied().ok_or(Error::ServiceNotRegistered)}
 pub const fn len(&self)->usize{self.len}
}
impl Default for ServiceRegistry{fn default()->Self{Self::new()}}