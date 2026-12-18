use crate::g4::{checked,error::Error};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Range{pub start:u64,pub end:u64}
impl Range{
 pub fn new(start:u64,len:u64)->Result<Self,Error>{if len==0{return Err(Error::BadProgramHeader)}Ok(Self{start,end:checked::end(start,len)?})}
 pub const fn overlaps(self,o:Self)->bool{self.start<o.end&&o.start<self.end}
 pub const fn contains(self,a:u64)->bool{a>=self.start&&a<self.end}
}
