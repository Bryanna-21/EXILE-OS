//! Authenticated update transaction state machine over a platform storage adapter.
use super::boot_auth::AuthenticatedImage;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateState { Empty, Staging, Staged, Verified, Committing, Committed, CommitUncertain, Aborted }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateError { InvalidState, Storage, Verification, CommitUncertain, RollbackFailed }

pub trait UpdateBackend {
    /// Write bytes to an inactive slot; must never modify the active boot slot.
    fn write_inactive(&mut self, slot:u8, image:&[u8])->Result<(),UpdateError>;
    /// Flush image bytes and metadata to durable media.
    fn flush_inactive(&mut self, slot:u8)->Result<(),UpdateError>;
    /// Verify that the staged bytes exactly match the authenticated digest/length receipt.
    fn verify_inactive(&self, slot:u8, receipt:&AuthenticatedImage)->Result<bool,UpdateError>;
    /// Atomically select the new slot and persist the boot-attempt journal.
    fn commit_slot_atomically(&mut self, slot:u8, version:u64)->Result<(),UpdateError>;
    /// Discard an inactive candidate. Must not alter the active slot.
    fn discard_inactive(&mut self, slot:u8)->Result<(),UpdateError>;
}

pub struct UpdateTransaction { state:UpdateState, inactive_slot:u8, verified:Option<AuthenticatedImage> }
impl UpdateTransaction {
    pub const fn new(inactive_slot:u8)->Self{Self{state:UpdateState::Empty,inactive_slot,verified:None}}
    pub const fn state(&self)->UpdateState{self.state}

    pub fn stage<B:UpdateBackend>(&mut self,backend:&mut B,image:&[u8])->Result<(),UpdateError>{
        if self.state!=UpdateState::Empty{return Err(UpdateError::InvalidState)}
        if image.is_empty(){return Err(UpdateError::Storage)}
        self.state=UpdateState::Staging;
        if backend.write_inactive(self.inactive_slot,image).is_err() || backend.flush_inactive(self.inactive_slot).is_err(){
            self.state=UpdateState::Aborted;
            let _=backend.discard_inactive(self.inactive_slot);
            return Err(UpdateError::Storage)
        }
        self.state=UpdateState::Staged;
        Ok(())
    }

    pub fn verify<B:UpdateBackend>(&mut self, backend:&mut B, receipt:&AuthenticatedImage)->Result<(),UpdateError>{
        if self.state!=UpdateState::Staged{return Err(UpdateError::InvalidState)}
        if receipt.image_len()==0 || receipt.version()==0 {self.state=UpdateState::Aborted;let _=backend.discard_inactive(self.inactive_slot);return Err(UpdateError::Verification)}
        let valid = backend.verify_inactive(self.inactive_slot,receipt).unwrap_or(false);
        if !valid {
            self.state=UpdateState::Aborted;
            let _=backend.discard_inactive(self.inactive_slot);
            return Err(UpdateError::Verification);
        }
        self.verified=Some(*receipt);
        self.state=UpdateState::Verified;
        Ok(())
    }

    pub fn commit<B:UpdateBackend>(&mut self,backend:&mut B)->Result<(),UpdateError>{
        if self.state!=UpdateState::Verified{return Err(UpdateError::InvalidState)}
        let receipt=self.verified.ok_or(UpdateError::Verification)?;
        self.state=UpdateState::Committing;
        match backend.commit_slot_atomically(self.inactive_slot,receipt.version()){
            Ok(())=>{self.state=UpdateState::Committed;Ok(())}
            Err(_)=>{self.state=UpdateState::CommitUncertain;Err(UpdateError::CommitUncertain)}
        }
    }

    pub fn abort<B:UpdateBackend>(&mut self,backend:&mut B)->Result<(),UpdateError>{
        if matches!(self.state,UpdateState::Committed|UpdateState::CommitUncertain|UpdateState::Aborted){return Err(UpdateError::InvalidState)}
        backend.discard_inactive(self.inactive_slot).map_err(|_|UpdateError::RollbackFailed)?;
        self.verified=None;
        self.state=UpdateState::Aborted;
        Ok(())
    }
}

pub const ATOMIC_PLATFORM_BACKEND_IMPLEMENTED:bool=false;

#[cfg(test)]
mod tests{
    use super::*;
    use super::super::boot_auth::ImageHasher;
    struct Backend{active:u8,staged:Option<u8>,staged_digest:[u8;32],staged_len:u64,fail_commit:bool}
    impl UpdateBackend for Backend{
        fn write_inactive(&mut self,slot:u8,image:&[u8])->Result<(),UpdateError>{self.staged=Some(slot);self.staged_digest=Hash.digest(image);self.staged_len=image.len() as u64;Ok(())}
        fn flush_inactive(&mut self,slot:u8)->Result<(),UpdateError>{if self.staged==Some(slot){Ok(())}else{Err(UpdateError::Storage)}}
        fn verify_inactive(&self,slot:u8,receipt:&AuthenticatedImage)->Result<bool,UpdateError>{Ok(self.staged==Some(slot) && self.staged_len==receipt.image_len() && self.staged_digest==*receipt.digest())}
        fn commit_slot_atomically(&mut self,slot:u8,_:u64)->Result<(),UpdateError>{if self.fail_commit{return Err(UpdateError::Storage)} self.active=slot;Ok(())}
        fn discard_inactive(&mut self,slot:u8)->Result<(),UpdateError>{if self.active==slot{return Err(UpdateError::RollbackFailed)} self.staged=None;self.staged_digest=[0;32];self.staged_len=0;Ok(())}
    }
    struct Hash;
    impl super::super::boot_auth::ImageHasher for Hash {
        fn digest(&self, bytes:&[u8])->[u8;32]{let mut d=[0;32];for(i,b)in bytes.iter().enumerate(){d[i%32]^=*b;}d}
    }
    struct Verify;
    impl super::super::boot_auth::SignatureVerifier for Verify {
        fn verify(&self,_:&[u8],digest:&[u8;32],signature:&[u8])->bool{signature==digest}
    }
    struct Root;
    impl super::super::key_policy::EnrollmentAuthorizer for Root {
        fn authorize_enrollment(&self,_:&super::super::key_policy::KeyRecord,s:&[u8])->bool{s==b"root"}
    }
    fn receipt()->AuthenticatedImage {
        let mut keys=super::super::key_policy::KeyRing::<1>::new();
        let key=super::super::key_policy::KeyRecord::new(super::super::boot_auth::KeyId([1;16]),b"pub",super::super::key_policy::KEY_USAGE_BOOT,1).unwrap();
        keys.enroll(key,b"root",&Root).unwrap();
        let bytes=b"candidate";
        let digest=Hash.digest(bytes);
        super::super::boot_auth::authenticate_image(
            super::super::boot_auth::ImageDescriptor{version:2,image_len:bytes.len() as u64,key_id:key.id()},
            bytes,&digest,&Hash,&Verify,&keys
        ).unwrap()
    }

    #[test]
    fn authenticated_staged_image_commits_only_after_exact_byte_verification(){
        let mut tx=UpdateTransaction::new(1);
        let mut backend=Backend{active:0,staged:None,staged_digest:[0;32],staged_len:0,fail_commit:false};
        let receipt=receipt();
        tx.stage(&mut backend,b"candidate").unwrap();
        tx.verify(&mut backend,&receipt).unwrap();
        tx.commit(&mut backend).unwrap();
        assert_eq!(backend.active,1);
        assert_eq!(tx.state(),UpdateState::Committed);
    }

    #[test]
    fn uncertain_commit_is_never_reported_or_aborted_as_success(){
        let mut tx=UpdateTransaction::new(1);
        let mut backend=Backend{active:0,staged:None,staged_digest:[0;32],staged_len:0,fail_commit:true};
        let receipt=receipt();
        tx.stage(&mut backend,b"candidate").unwrap();
        tx.verify(&mut backend,&receipt).unwrap();
        assert_eq!(tx.commit(&mut backend),Err(UpdateError::CommitUncertain));
        assert_eq!(tx.state(),UpdateState::CommitUncertain);
        assert_eq!(tx.abort(&mut backend),Err(UpdateError::InvalidState));
        assert_eq!(backend.active,0);
    }}
