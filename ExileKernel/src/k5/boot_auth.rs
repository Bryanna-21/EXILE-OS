//! Boot-image authentication pipeline contracts.
//! Hashing and signature verification are intentionally delegated to reviewed implementations.
pub use super::key_policy::KeyId;
use super::key_policy::{TrustStore, KEY_USAGE_BOOT};

pub const SHA256_BYTES: usize = 32;
pub const MAX_SIGNATURE_BYTES: usize = 512;
/// Domain separation and format version for the bytes authenticated by K5.
pub const IMAGE_STATEMENT_DOMAIN: &[u8] = b"EXILE-EUK-K5-IMAGE-V1\\0";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImageDescriptor {
    pub version: u64,
    pub image_len: u64,
    pub key_id: KeyId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthError {
    EmptyImage,
    InvalidVersion,
    LengthMismatch,
    SignatureMissing,
    SignatureTooLarge,
    UnknownKey,
    RevokedOrWrongUsage,
    DigestMismatch,
    SignatureRejected,
}

/// A reviewed streaming SHA-256 provider.
///
/// The ordered parts supplied to this trait are the canonical signed statement:
/// domain, little-endian version, little-endian image length, 16-byte key id,
/// and exact image bytes. Implementations must hash every part in order without
/// inserting, omitting, or reordering bytes. A provider must be a real SHA-256
/// implementation; test doubles are not production cryptography.
pub trait ImageHasher {
    fn digest_parts(&self, parts: &[&[u8]]) -> [u8; SHA256_BYTES];
}

pub trait SignatureVerifier {
    /// Verify the signature over the domain-separated artifact digest using the supplied public key.
    fn verify(&self, public_key: &[u8], digest: &[u8; SHA256_BYTES], signature: &[u8]) -> bool;
}

/// Computes the exact K5 signed-statement digest without allocating or concatenating
/// the image. The metadata encoding is fixed-width and endian-stable.
pub fn digest_artifact<H: ImageHasher>(
    hasher: &H,
    descriptor: &ImageDescriptor,
    image: &[u8],
) -> [u8; SHA256_BYTES] {
    let version = descriptor.version.to_le_bytes();
    let image_len = descriptor.image_len.to_le_bytes();
    hasher.digest_parts(&[
        IMAGE_STATEMENT_DOMAIN,
        &version,
        &image_len,
        &descriptor.key_id.0,
        image,
    ])
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuthenticatedImage {
    version: u64,
    image_len: u64,
    key_id: KeyId,
    digest: [u8; SHA256_BYTES],
}
impl AuthenticatedImage {
    pub const fn version(&self) -> u64 {
        self.version
    }
    pub const fn image_len(&self) -> u64 {
        self.image_len
    }
    pub const fn key_id(&self) -> KeyId {
        self.key_id
    }
    pub const fn digest(&self) -> &[u8; SHA256_BYTES] {
        &self.digest
    }
}

/// Returns a receipt only after the selected active boot key accepts the exact
/// canonical artifact statement. The caller must obtain bytes from its bounded
/// image reader; this routine never reads firmware or storage itself.
pub fn authenticate_image<H: ImageHasher, V: SignatureVerifier, K: TrustStore>(
    descriptor: ImageDescriptor,
    image: &[u8],
    signature: &[u8],
    hasher: &H,
    verifier: &V,
    keys: &K,
) -> Result<AuthenticatedImage, AuthError> {
    if image.is_empty() {
        return Err(AuthError::EmptyImage);
    }
    if descriptor.version == 0 {
        return Err(AuthError::InvalidVersion);
    }
    if u64::try_from(image.len()).ok() != Some(descriptor.image_len) {
        return Err(AuthError::LengthMismatch);
    }
    if signature.is_empty() {
        return Err(AuthError::SignatureMissing);
    }
    if signature.len() > MAX_SIGNATURE_BYTES {
        return Err(AuthError::SignatureTooLarge);
    }
    let key = keys
        .lookup(descriptor.key_id)
        .ok_or(AuthError::UnknownKey)?;
    if !key.permits(KEY_USAGE_BOOT) {
        return Err(AuthError::RevokedOrWrongUsage);
    }
    let digest = digest_artifact(hasher, &descriptor, image);
    if !verifier.verify(key.material(), &digest, signature) {
        return Err(AuthError::SignatureRejected);
    }
    Ok(AuthenticatedImage {
        version: descriptor.version,
        image_len: descriptor.image_len,
        key_id: descriptor.key_id,
        digest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::key_policy::{EnrollmentAuthorizer, KeyRecord, KeyRing};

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
    impl SignatureVerifier for Verify {
        fn verify(&self, key: &[u8], digest: &[u8; 32], signature: &[u8]) -> bool {
            key == b"pub" && signature == digest
        }
    }

    struct Root;
    impl EnrollmentAuthorizer for Root {
        fn authorize_enrollment(&self, _: &KeyRecord, signature: &[u8]) -> bool {
            signature == b"root"
        }
    }

    fn test_keys() -> KeyRing<2> {
        let mut ring = KeyRing::<2>::new();
        let first = KeyRecord::new(KeyId([7; 16]), b"pub", KEY_USAGE_BOOT, 1).unwrap();
        let second = KeyRecord::new(KeyId([8; 16]), b"pub", KEY_USAGE_BOOT, 1).unwrap();
        ring.enroll(first, b"root", &Root).unwrap();
        ring.enroll(second, b"root", &Root).unwrap();
        ring
    }

    #[test]
    fn authentication_requires_active_boot_key_and_exact_signature() {
        let ring = test_keys();
        let image = b"kernel image";
        let descriptor = ImageDescriptor {
            version: 4,
            image_len: image.len() as u64,
            key_id: KeyId([7; 16]),
        };
        let digest = digest_artifact(&Hash, &descriptor, image);
        let receipt =
            authenticate_image(descriptor, image, &digest, &Hash, &Verify, &ring).unwrap();
        assert_eq!(receipt.version(), 4);
        assert_eq!(receipt.key_id(), descriptor.key_id);
        assert_eq!(
            authenticate_image(descriptor, image, b"wrong", &Hash, &Verify, &ring),
            Err(AuthError::SignatureRejected)
        );
    }

    #[test]
    fn signature_binds_version_and_signing_key_identity() {
        let ring = test_keys();
        let image = b"kernel image";
        let original = ImageDescriptor {
            version: 4,
            image_len: image.len() as u64,
            key_id: KeyId([7; 16]),
        };
        let signature = digest_artifact(&Hash, &original, image);

        let changed_version = ImageDescriptor {
            version: 5,
            ..original
        };
        assert_eq!(
            authenticate_image(changed_version, image, &signature, &Hash, &Verify, &ring),
            Err(AuthError::SignatureRejected)
        );

        let changed_key = ImageDescriptor {
            key_id: KeyId([8; 16]),
            ..original
        };
        assert_eq!(
            authenticate_image(changed_key, image, &signature, &Hash, &Verify, &ring),
            Err(AuthError::SignatureRejected)
        );
    }

    #[test]
    fn digest_is_domain_and_metadata_separated() {
        let image = b"kernel image";
        let first = ImageDescriptor {
            version: 1,
            image_len: image.len() as u64,
            key_id: KeyId([1; 16]),
        };
        let second = ImageDescriptor {
            version: 2,
            ..first
        };
        assert_ne!(
            digest_artifact(&Hash, &first, image),
            digest_artifact(&Hash, &second, image)
        );
        assert_ne!(IMAGE_STATEMENT_DOMAIN, b"EXILE-EUK-K5-UPDATE-V1\\0");
    }
}
