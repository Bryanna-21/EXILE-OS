//! Fixed-capacity, allocation-free security audit ring.
#[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum EventKind { SyscallDenied, SyscallFailed, BadPointer, BadHandle, CapabilityDenied, IpcDenied, ReturnRejected, ProcessExit }
#[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct Event { pub sequence:u64,pub owner:u64,pub code:u16,pub kind:EventKind }
pub struct AuditRing<const N:usize>{items:[Option<Event>;N],next:usize,len:usize,sequence:u64,dropped:u64}
impl<const N:usize> AuditRing<N>{pub const fn new()->Self{Self{items:[None;N],next:0,len:0,sequence:0,dropped:0}}
 pub fn record(&mut self,owner:u64,kind:EventKind,code:u16){if N==0{self.dropped=self.dropped.saturating_add(1);return} let Some(seq)=self.sequence.checked_add(1) else {self.dropped=self.dropped.saturating_add(1);return}; self.sequence=seq; if self.len==N{self.dropped=self.dropped.saturating_add(1)}else{self.len+=1} self.items[self.next]=Some(Event{sequence:seq,owner,code,kind});self.next=(self.next+1)%N;}
 pub const fn len(&self)->usize{self.len} pub const fn dropped(&self)->u64{self.dropped}
 pub fn oldest_first(&self)->impl Iterator<Item=Event>+'_ {(0..self.len).filter_map(move|i|{let start=(self.next+N-self.len)%N;self.items[(start+i)%N]})}
}
impl<const N:usize> Default for AuditRing<N>{fn default()->Self{Self::new()}}
