//! Boot-image authentication pipeline contracts.
//! Hashing and signature verification are intentionally delegated to reviewed implementations.
pub use super::key_policy::KeyId;
use super::key_policy::{TrustStore, KEY_USAGE_BOOT};

pub const SHA256_BYTES: usize = 32;
pub const MAX_SIGNATURE_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImageDescriptor { pub version: u64, pub image_len: u64, pub key_id: KeyId }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthError {
    EmptyImage, InvalidVersion, LengthMismatch, SignatureMissing, SignatureTooLarge,
    UnknownKey, RevokedOrWrongUsage, DigestMismatch, SignatureRejected,
}

pub trait ImageHasher { fn digest(&self, image: &[u8]) -> [u8; SHA256_BYTES]; }
pub trait SignatureVerifier {
    /// Verify the signature over the domain-separated digest using the supplied public key.
    fn verify(&self, public_key: &[u8], digest: &[u8; SHA256_BYTES], signature: &[u8]) -> bool;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuthenticatedImage {
    version: u64,
    image_len: u64,
    key_id: KeyId,
    digest: [u8; SHA256_BYTES],
}
impl AuthenticatedImage {
    pub const fn version(&self) -> u64 { self.version }
    pub const fn image_len(&self) -> u64 { self.image_len }
    pub const fn key_id(&self) -> KeyId { self.key_id }
    pub const fn digest(&self) -> &[u8; SHA256_BYTES] { &self.digest }
}

/// Returns an unforgeable-by-safe-callers receipt only after the selected active boot key
/// accepts the exact image bytes and signature. The caller must obtain bytes from its bounded
/// image reader; this routine never reads firmware or storage itself.
pub fn authenticate_image<H: ImageHasher, V: SignatureVerifier, K: TrustStore>(
    descriptor: ImageDescriptor, image: &[u8], signature: &[u8],
    hasher: &H, verifier: &V, keys: &K,
) -> Result<AuthenticatedImage, AuthError> {
    if image.is_empty() { return Err(AuthError::EmptyImage); }
    if descriptor.version == 0 { return Err(AuthError::InvalidVersion); }
    if u64::try_from(image.len()).ok() != Some(descriptor.image_len) { return Err(AuthError::LengthMismatch); }
    if signature.is_empty() { return Err(AuthError::SignatureMissing); }
    if signature.len() > MAX_SIGNATURE_BYTES { return Err(AuthError::SignatureTooLarge); }
    let key = keys.lookup(descriptor.key_id).ok_or(AuthError::UnknownKey)?;
    if !key.permits(KEY_USAGE_BOOT) { return Err(AuthError::RevokedOrWrongUsage); }
    let digest = hasher.digest(image);
    if !verifier.verify(key.material(), &digest, signature) { return Err(AuthError::SignatureRejected); }
    Ok(AuthenticatedImage { version: descriptor.version, image_len: descriptor.image_len, key_id: descriptor.key_id, digest })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::key_policy::{EnrollmentAuthorizer, KeyRecord, KeyRing};
    struct Hash;
    impl ImageHasher for Hash { fn digest(&self, bytes: &[u8]) -> [u8;32] { let mut d=[0;32]; for (i,b) in bytes.iter().enumerate(){d[i%32]^=*b;} d } }
    struct Verify;
    impl SignatureVerifier for Verify { fn verify(&self, key:&[u8], digest:&[u8;32], sig:&[u8])->bool { key==b"pub" && sig==digest } }
    struct Root;
    impl EnrollmentAuthorizer for Root { fn authorize_enrollment(&self,_:&KeyRecord,s:&[u8])->bool{s==b"root"} }
    #[test]
    fn authentication_requires_active_boot_key_and_exact_signature() {
        let mut ring=KeyRing::<2>::new();
        let key=KeyRecord::new(KeyId([7;16]),b"pub",KEY_USAGE_BOOT,1).unwrap();
        ring.enroll(key,b"root",&Root).unwrap();
        let image=b"kernel image";
        let digest=Hash.digest(image);
        let desc=ImageDescriptor{version:4,image_len:image.len() as u64,key_id:key.id()};
        let receipt=authenticate_image(desc,image,&digest,&Hash,&Verify,&ring).unwrap();
        assert_eq!(receipt.version(),4);
        assert_eq!(authenticate_image(desc,image,b"wrong",&Hash,&Verify,&ring),Err(AuthError::SignatureRejected));
    }
}
