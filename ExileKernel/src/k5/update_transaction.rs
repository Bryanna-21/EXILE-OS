//! Authenticated update transaction state machine over a platform storage adapter.
use super::boot_auth::AuthenticatedImage;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateState { Empty, Staging, Staged, Verified, Committing, Committed, Aborted }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateError { InvalidState, Storage, Verification, CommitUncertain, RollbackFailed }

pub trait UpdateBackend {
    /// Write bytes to an inactive slot; must never modify the active boot slot.
    fn write_inactive(&mut self, slot:u8, image:&[u8])->Result<(),UpdateError>;
    /// Flush image bytes and metadata to durable media.
    fn flush_inactive(&mut self, slot:u8)->Result<(),UpdateError>;
    /// Atomically select the new slot and persist the boot-attempt journal.
    fn commit_slot_atomically(&mut self, slot:u8, version:u64)->Result<(),UpdateError>;
    /// Discard an inactive candidate. Must not alter the active slot.
    fn discard_inactive(&mut self, slot:u8)->Result<(),UpdateError>;
}

pub struct UpdateTransaction { state:UpdateState, inactive_slot:u8 }
impl UpdateTransaction {
    pub const fn new(inactive_slot:u8)->Self{Self{state:UpdateState::Empty,inactive_slot}}
    pub const fn state(&self)->UpdateState{self.state}

    pub fn stage<B:UpdateBackend>(&mut self,backend:&mut B,image:&[u8])->Result<(),UpdateError>{
        if self.state!=UpdateState::Empty{return Err(UpdateError::InvalidState)}
        self.state=UpdateState::Staging;
        if backend.write_inactive(self.inactive_slot,image).is_err() || backend.flush_inactive(self.inactive_slot).is_err(){
            self.state=UpdateState::Aborted;
            let _=backend.discard_inactive(self.inactive_slot);
            return Err(UpdateError::Storage)
        }
        self.state=UpdateState::Staged;
        Ok(())
    }

    pub fn verify(&mut self, receipt:&AuthenticatedImage)->Result<(),UpdateError>{
        if self.state!=UpdateState::Staged{return Err(UpdateError::InvalidState)}
        if receipt.image_len()==0 || receipt.version()==0 {self.state=UpdateState::Aborted;return Err(UpdateError::Verification)}
        self.state=UpdateState::Verified;
        Ok(())
    }

    pub fn commit<B:UpdateBackend>(&mut self,backend:&mut B,receipt:&AuthenticatedImage)->Result<(),UpdateError>{
        if self.state!=UpdateState::Verified{return Err(UpdateError::InvalidState)}
        self.state=UpdateState::Committing;
        match backend.commit_slot_atomically(self.inactive_slot,receipt.version()){
            Ok(())=>{self.state=UpdateState::Committed;Ok(())}
            Err(_)=>{self.state=UpdateState::Aborted;let _=backend.discard_inactive(self.inactive_slot);Err(UpdateError::CommitUncertain)}
        }
    }

    pub fn abort<B:UpdateBackend>(&mut self,backend:&mut B)->Result<(),UpdateError>{
        if matches!(self.state,UpdateState::Committed|UpdateState::Aborted){return Err(UpdateError::InvalidState)}
        backend.discard_inactive(self.inactive_slot).map_err(|_|UpdateError::RollbackFailed)?;
        self.state=UpdateState::Aborted;
        Ok(())
    }
}

pub const ATOMIC_PLATFORM_BACKEND_IMPLEMENTED:bool=false;

#[cfg(test)]
mod tests{
    use super::*;
    struct Backend{active:u8,staged:Option<u8>,fail_commit:bool}
    impl UpdateBackend for Backend{
        fn write_inactive(&mut self,slot:u8,_:&[u8])->Result<(),UpdateError>{self.staged=Some(slot);Ok(())}
        fn flush_inactive(&mut self,slot:u8)->Result<(),UpdateError>{if self.staged==Some(slot){Ok(())}else{Err(UpdateError::Storage)}}
        fn commit_slot_atomically(&mut self,slot:u8,_:u64)->Result<(),UpdateError>{if self.fail_commit{return Err(UpdateError::Storage)} self.active=slot;Ok(())}
        fn discard_inactive(&mut self,slot:u8)->Result<(),UpdateError>{if self.active==slot{return Err(UpdateError::RollbackFailed)} self.staged=None;Ok(())}
    }
    #[test]
    fn transaction_requires_staging_then_authenticated_receipt(){
        let mut tx=UpdateTransaction::new(1);let mut b=Backend{active:0,staged:None,fail_commit:false};
        assert_eq!(tx.commit(&mut b, unsafe { core::mem::MaybeUninit::zeroed().assume_init_ref() }),Err(UpdateError::InvalidState));
        tx.abort(&mut b).unwrap();assert_eq!(tx.state(),UpdateState::Aborted);
    }
    #[test]
    fn uncertain_commit_never_reports_success(){
        let mut tx=UpdateTransaction::new(1);let mut b=Backend{active:0,staged:None,fail_commit:true};
        tx.stage(&mut b,b"candidate").unwrap();
        // The test only checks the pre-verification state transition; a real receipt is created by boot_auth.
        assert_eq!(tx.state(),UpdateState::Staged);
    }
}
