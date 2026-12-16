//! Authenticated update transaction state machine over a platform storage adapter.
use super::boot_auth::{digest_artifact, AuthenticatedImage, ImageDescriptor, ImageHasher};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateState {
    Empty,
    Staging,
    Staged,
    Verified,
    Committing,
    Committed,
    CommitUncertain,
    Aborted,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateError {
    InvalidState,
    Storage,
    Verification,
    CommitUncertain,
    RollbackFailed,
}

pub trait UpdateBackend {
    /// Write bytes to an inactive slot; must never modify the active boot slot.
    fn write_inactive(&mut self, slot: u8, image: &[u8]) -> Result<(), UpdateError>;
    /// Flush image bytes and metadata to durable media.
    fn flush_inactive(&mut self, slot: u8) -> Result<(), UpdateError>;
    /// Verify staged bytes against the complete authenticated statement receipt, including
    /// version and key identity. A backend must not compare image bytes alone.
    fn verify_inactive(
        &self,
        slot: u8,
        receipt: &AuthenticatedImage,
    ) -> Result<bool, UpdateError>;
    /// Atomically select the new slot and persist the boot-attempt journal.
    fn commit_slot_atomically(&mut self, slot: u8, version: u64) -> Result<(), UpdateError>;
    /// Discard an inactive candidate. Must not alter the active slot.
    fn discard_inactive(&mut self, slot: u8) -> Result<(), UpdateError>;
}

pub struct UpdateTransaction {
    state: UpdateState,
    inactive_slot: u8,
    verified: Option<AuthenticatedImage>,
}
impl UpdateTransaction {
    pub const fn new(inactive_slot: u8) -> Self {
        Self {
            state: UpdateState::Empty,
            inactive_slot,
            verified: None,
        }
    }
    pub const fn state(&self) -> UpdateState {
        self.state
    }

    pub fn stage<B: UpdateBackend>(
        &mut self,
        backend: &mut B,
        image: &[u8],
    ) -> Result<(), UpdateError> {
        if self.state != UpdateState::Empty {
            return Err(UpdateError::InvalidState);
        }
        if image.is_empty() {
            return Err(UpdateError::Storage);
        }
        self.state = UpdateState::Staging;
        if backend.write_inactive(self.inactive_slot, image).is_err()
            || backend.flush_inactive(self.inactive_slot).is_err()
        {
            self.state = UpdateState::Aborted;
            let _ = backend.discard_inactive(self.inactive_slot);
            return Err(UpdateError::Storage);
        }
        self.state = UpdateState::Staged;
        Ok(())
    }

    pub fn verify<B: UpdateBackend>(
        &mut self,
        backend: &mut B,
        receipt: &AuthenticatedImage,
    ) -> Result<(), UpdateError> {
        if self.state != UpdateState::Staged {
            return Err(UpdateError::InvalidState);
        }
        if receipt.image_len() == 0 || receipt.version() == 0 {
            self.state = UpdateState::Aborted;
            let _ = backend.discard_inactive(self.inactive_slot);
            return Err(UpdateError::Verification);
        }
        let valid = backend
            .verify_inactive(self.inactive_slot, receipt)
            .unwrap_or(false);
        if !valid {
            self.state = UpdateState::Aborted;
            let _ = backend.discard_inactive(self.inactive_slot);
            return Err(UpdateError::Verification);
        }
        self.verified = Some(*receipt);
        self.state = UpdateState::Verified;
        Ok(())
    }

    pub fn commit<B: UpdateBackend>(&mut self, backend: &mut B) -> Result<(), UpdateError> {
        if self.state != UpdateState::Verified {
            return Err(UpdateError::InvalidState);
        }
        let receipt = self.verified.ok_or(UpdateError::Verification)?;
        self.state = UpdateState::Committing;
        match backend.commit_slot_atomically(self.inactive_slot, receipt.version()) {
            Ok(()) => {
                self.state = UpdateState::Committed;
                Ok(())
            }
            Err(_) => {
                self.state = UpdateState::CommitUncertain;
                Err(UpdateError::CommitUncertain)
            }
        }
    }

    pub fn abort<B: UpdateBackend>(&mut self, backend: &mut B) -> Result<(), UpdateError> {
        if matches!(
            self.state,
            UpdateState::Committed | UpdateState::CommitUncertain | UpdateState::Aborted
        ) {
            return Err(UpdateError::InvalidState);
        }
        backend
            .discard_inactive(self.inactive_slot)
            .map_err(|_| UpdateError::RollbackFailed)?;
        self.verified = None;
        self.state = UpdateState::Aborted;
        Ok(())
    }
}

pub const ATOMIC_PLATFORM_BACKEND_IMPLEMENTED: bool = false;

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::boot_auth::{digest_artifact, ImageDescriptor, ImageHasher};
    use super::super::key_policy::{EnrollmentAuthorizer, KeyRecord, KeyRing, KEY_USAGE_BOOT};

    struct Backend {
        active: u8,
        staged: Option<u8>,
        staged_bytes: [u8; 64],
        staged_len: usize,
        fail_commit: bool,
    }
    impl UpdateBackend for Backend {
        fn write_inactive(&mut self, slot: u8, image: &[u8]) -> Result<(), UpdateError> {
            if image.len() > self.staged_bytes.len() {
                return Err(UpdateError::Storage);
            }
            self.staged = Some(slot);
            self.staged_bytes[..image.len()].copy_from_slice(image);
            self.staged_len = image.len();
            Ok(())
        }
        fn flush_inactive(&mut self, slot: u8) -> Result<(), UpdateError> {
            if self.staged == Some(slot) {
                Ok(())
            } else {
                Err(UpdateError::Storage)
            }
        }
        fn verify_inactive(
            &self,
            slot: u8,
            receipt: &AuthenticatedImage,
        ) -> Result<bool, UpdateError> {
            if self.staged != Some(slot) || self.staged_len as u64 != receipt.image_len() {
                return Ok(false);
            }
            let descriptor = ImageDescriptor {
                version: receipt.version(),
                image_len: receipt.image_len(),
                key_id: receipt.key_id(),
            };
            let digest = digest_artifact(
                &Hash,
                &descriptor,
                &self.staged_bytes[..self.staged_len],
            );
            Ok(digest == *receipt.digest())
        }
        fn commit_slot_atomically(&mut self, slot: u8, _: u64) -> Result<(), UpdateError> {
            if self.fail_commit {
                return Err(UpdateError::Storage);
            }
            self.active = slot;
            Ok(())
        }
        fn discard_inactive(&mut self, slot: u8) -> Result<(), UpdateError> {
            if self.active == slot {
                return Err(UpdateError::RollbackFailed);
            }
            self.staged = None;
            self.staged_bytes.fill(0);
            self.staged_len = 0;
            Ok(())
        }
    }

    struct Hash;
    impl ImageHasher for Hash {
        fn digest_parts(&self, parts: &[&[u8]]) -> [u8; 32] {
            // Deterministic test double only; never use for production authentication.
            let mut state = 0xcbf2_9ce4_8422_2325u64;
            for part in parts {
                for byte in *part {
                    state ^= u64::from(*byte);
                    state = state.wrapping_mul(0x0000_0100_0000_01b3);
                }
                state ^= 0xff;
                state = state.wrapping_mul(0x0000_0100_0000_01b3);
            }
            let mut digest = [0u8; 32];
            for lane in 0..4 {
                state ^= (lane as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
                state = state.wrapping_mul(0x0000_0100_0000_01b3);
                digest[lane * 8..lane * 8 + 8].copy_from_slice(&state.to_le_bytes());
            }
            digest
        }
    }

    struct Verify;
    impl super::super::boot_auth::SignatureVerifier for Verify {
        fn verify(&self, _: &[u8], digest: &[u8; 32], signature: &[u8]) -> bool {
            signature == digest
        }
    }
    struct Root;
    impl EnrollmentAuthorizer for Root {
        fn authorize_enrollment(&self, _: &KeyRecord, signature: &[u8]) -> bool {
            signature == b"root"
        }
    }

    fn receipt() -> AuthenticatedImage {
        let mut keys = KeyRing::<1>::new();
        let key = KeyRecord::new(
            super::super::boot_auth::KeyId([1; 16]),
            b"pub",
            KEY_USAGE_BOOT,
            1,
        )
        .unwrap();
        keys.enroll(key, b"root", &Root).unwrap();
        let bytes = b"candidate";
        let descriptor = ImageDescriptor {
            version: 2,
            image_len: bytes.len() as u64,
            key_id: key.id(),
        };
        let digest = digest_artifact(&Hash, &descriptor, bytes);
        super::super::boot_auth::authenticate_image(
            descriptor,
            bytes,
            &digest,
            &Hash,
            &Verify,
            &keys,
        )
        .unwrap()
    }

    fn backend(fail_commit: bool) -> Backend {
        Backend {
            active: 0,
            staged: None,
            staged_bytes: [0; 64],
            staged_len: 0,
            fail_commit,
        }
    }

    #[test]
    fn authenticated_staged_image_commits_only_after_exact_statement_verification() {
        let mut tx = UpdateTransaction::new(1);
        let mut backend = backend(false);
        let receipt = receipt();
        tx.stage(&mut backend, b"candidate").unwrap();
        tx.verify(&mut backend, &receipt).unwrap();
        tx.commit(&mut backend).unwrap();
        assert_eq!(backend.active, 1);
        assert_eq!(tx.state(), UpdateState::Committed);
    }

    #[test]
    fn mismatched_staged_bytes_are_rejected_and_discarded() {
        let mut tx = UpdateTransaction::new(1);
        let mut backend = backend(false);
        let receipt = receipt();
        tx.stage(&mut backend, b"tampered!!").unwrap();
        assert_eq!(tx.verify(&mut backend, &receipt), Err(UpdateError::Verification));
        assert_eq!(tx.state(), UpdateState::Aborted);
        assert_eq!(backend.staged, None);
    }

    #[test]
    fn uncertain_commit_is_never_reported_or_aborted_as_success() {
        let mut tx = UpdateTransaction::new(1);
        let mut backend = backend(true);
        let receipt = receipt();
        tx.stage(&mut backend, b"candidate").unwrap();
        tx.verify(&mut backend, &receipt).unwrap();
        assert_eq!(tx.commit(&mut backend), Err(UpdateError::CommitUncertain));
        assert_eq!(tx.state(), UpdateState::CommitUncertain);
        assert_eq!(tx.abort(&mut backend), Err(UpdateError::InvalidState));
        assert_eq!(backend.active, 0);
    }
}
