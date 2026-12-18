use crate::{elf::STACK_BASE,g4::{error::Error,load_plan::LoadPlan}};
#[derive(Debug,Clone,Copy)]
pub struct RollbackLedger{starts:[Option<u64>;17],len:usize}
impl RollbackLedger{
 pub const fn new()->Self{Self{starts:[None;17],len:0}}
 pub fn from_plan(p:&LoadPlan)->Result<Self,Error>{let mut j=Self::new();for s in p.segments.iter().flatten(){j.record(s.mapped.start)?}j.record(STACK_BASE)?;Ok(j)}
 pub fn record(&mut self,start:u64)->Result<(),Error>{if self.len==17||self.starts[..self.len].iter().flatten().any(|&v|v==start){return Err(Error::MappingCapacity)}self.starts[self.len]=Some(start);self.len+=1;Ok(())}
 pub fn len(&self)->usize{self.len}
 pub fn reverse(&self)->impl Iterator<Item=u64>+'_ {self.starts[..self.len].iter().rev().filter_map(|v|*v)}
}
impl Default for RollbackLedger{fn default()->Self{Self::new()}}
