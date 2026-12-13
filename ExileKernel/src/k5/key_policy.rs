//! Fixed-capacity boot-key policy. Cryptographic enrollment authorization is supplied by a
//! reviewed platform verifier; this module stores policy and never implements cryptography.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct KeyId(pub [u8; 16]);

pub const MAX_PUBLIC_KEY_BYTES: usize = 64;
pub const KEY_USAGE_BOOT: u8 = 1 << 0;
pub const KEY_USAGE_UPDATE: u8 = 1 << 1;
pub const KEY_USAGE_RECOVERY: u8 = 1 << 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyState { Active, Revoked }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyPolicyError {
    EmptyKey, KeyTooLarge, InvalidUsage, Duplicate, Capacity, UnknownKey,
    AlreadyRevoked, AuthorizationDenied,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyRecord {
    id: KeyId,
    material: [u8; MAX_PUBLIC_KEY_BYTES],
    material_len: u8,
    usage: u8,
    generation: u64,
    state: KeyState,
}

impl KeyRecord {
    pub fn new(id: KeyId, material: &[u8], usage: u8, generation: u64) -> Result<Self, KeyPolicyError> {
        if material.is_empty() { return Err(KeyPolicyError::EmptyKey); }
        if material.len() > MAX_PUBLIC_KEY_BYTES { return Err(KeyPolicyError::KeyTooLarge); }
        if usage == 0 || usage & !(KEY_USAGE_BOOT | KEY_USAGE_UPDATE | KEY_USAGE_RECOVERY) != 0 {
            return Err(KeyPolicyError::InvalidUsage);
        }
        let mut bytes = [0; MAX_PUBLIC_KEY_BYTES];
        bytes[..material.len()].copy_from_slice(material);
        Ok(Self { id, material: bytes, material_len: material.len() as u8, usage, generation, state: KeyState::Active })
    }
    pub const fn id(&self) -> KeyId { self.id }
    pub fn material(&self) -> &[u8] { &self.material[..self.material_len as usize] }
    pub const fn usage(&self) -> u8 { self.usage }
    pub const fn generation(&self) -> u64 { self.generation }
    pub const fn state(&self) -> KeyState { self.state }
    pub const fn permits(&self, usage: u8) -> bool {
        matches!(self.state, KeyState::Active) && self.usage & usage == usage
    }
}

pub trait EnrollmentAuthorizer {
    /// Verify a root-authorized enrollment statement over the canonical candidate record.
    /// Implementations must use a reviewed signature algorithm and constant-time comparison.
    fn authorize_enrollment(&self, candidate: &KeyRecord, root_signature: &[u8]) -> bool;
}

pub trait RevocationAuthorizer {
    fn authorize_revocation(&self, key: KeyId, generation: u64, root_signature: &[u8]) -> bool;
}

pub trait TrustStore {
    fn lookup(&self, id: KeyId) -> Option<KeyRecord>;
}

pub struct KeyRing<const N: usize> { records: [Option<KeyRecord>; N], len: usize }

impl<const N: usize> KeyRing<N> {
    pub const fn new() -> Self { Self { records: [None; N], len: 0 } }
    pub const fn len(&self) -> usize { self.len }
    pub const fn is_empty(&self) -> bool { self.len == 0 }

    pub fn enroll<A: EnrollmentAuthorizer>(&mut self, candidate: KeyRecord, signature: &[u8], authority: &A) -> Result<(), KeyPolicyError> {
        if self.records[..self.len].iter().flatten().any(|r| r.id == candidate.id) {
            return Err(KeyPolicyError::Duplicate);
        }
        if self.len == N { return Err(KeyPolicyError::Capacity); }
        if !authority.authorize_enrollment(&candidate, signature) {
            return Err(KeyPolicyError::AuthorizationDenied);
        }
        self.records[self.len] = Some(candidate);
        self.len += 1;
        Ok(())
    }

    pub fn revoke<A: RevocationAuthorizer>(&mut self, id: KeyId, signature: &[u8], authority: &A) -> Result<(), KeyPolicyError> {
        let index = self.records[..self.len].iter().position(|entry| entry.is_some_and(|r| r.id == id))
            .ok_or(KeyPolicyError::UnknownKey)?;
        let record = self.records[index].as_mut().ok_or(KeyPolicyError::UnknownKey)?;
        if record.state == KeyState::Revoked { return Err(KeyPolicyError::AlreadyRevoked); }
        if !authority.authorize_revocation(id, record.generation, signature) {
            return Err(KeyPolicyError::AuthorizationDenied);
        }
        record.state = KeyState::Revoked;
        Ok(())
    }
}

impl<const N: usize> TrustStore for KeyRing<N> {
    fn lookup(&self, id: KeyId) -> Option<KeyRecord> {
        self.records[..self.len].iter().flatten().find(|record| record.id == id).copied()
    }
}

impl<const N: usize> Default for KeyRing<N> { fn default() -> Self { Self::new() } }

#[cfg(test)]
mod tests {
    use super::*;
    struct Allow;
    impl EnrollmentAuthorizer for Allow {
        fn authorize_enrollment(&self, _: &KeyRecord, signature: &[u8]) -> bool { signature == b"root-ok" }
    }
    impl RevocationAuthorizer for Allow {
        fn authorize_revocation(&self, _: KeyId, _: u64, signature: &[u8]) -> bool { signature == b"root-ok" }
    }
    #[test]
    fn enrollment_requires_root_authorization_and_usage_is_scoped() {
        let mut ring = KeyRing::<2>::new();
        let key = KeyRecord::new(KeyId([1;16]), b"public-key", KEY_USAGE_BOOT, 1).unwrap();
        assert_eq!(ring.enroll(key, b"bad", &Allow), Err(KeyPolicyError::AuthorizationDenied));
        ring.enroll(key, b"root-ok", &Allow).unwrap();
        assert!(ring.lookup(key.id()).unwrap().permits(KEY_USAGE_BOOT));
        assert!(!ring.lookup(key.id()).unwrap().permits(KEY_USAGE_UPDATE));
    }
    #[test]
    fn revoked_key_remains_auditable_but_is_not_permitted() {
        let mut ring = KeyRing::<1>::new();
        let key = KeyRecord::new(KeyId([2;16]), b"key", KEY_USAGE_BOOT, 3).unwrap();
        ring.enroll(key, b"root-ok", &Allow).unwrap();
        ring.revoke(key.id(), b"root-ok", &Allow).unwrap();
        let stored = ring.lookup(key.id()).unwrap();
        assert_eq!(stored.state(), KeyState::Revoked);
        assert!(!stored.permits(KEY_USAGE_BOOT));
    }
}
