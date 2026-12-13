//! Host tests for the A3 authorization bridge. MockVerifier is a test double,
//! not cryptography; production verification remains delegated to A1.
use super::authorization::{authorize_bootinfo, authorize_multiboot, AuthorizationError};
use crate::bootinfo::{
    BootInfo, MemRegion, ARCH_X86_64, MAGIC, MEM_REGION_SIZE, SIZE, VERSION,
};
use crate::guardian::boot::{
    BootSecurityConfig, BootTrustError, BootTrustSession, BuiltinDigest,
    DigestAlgorithm, ImageDescriptor, ImageFormat, ImageIdentity, ImageParams,
    KeyStore, RecoveryPolicy, TrustState, VerificationMetadata,
};
use crate::guardian::boot::digest::{sha256, ct_eq_bytes};
use crate::guardian::boot::error::Result;
use crate::guardian::boot::image_statement_bytes;
use crate::guardian::boot::public_key::{KeyId, KeyUsage, PublicKey};
use crate::guardian::boot::signature::{Signature, SignatureAlgorithm, SignatureVerifier};
use crate::guardian::boot::trust_anchor::{
    enrollment_statement_bytes, ExternalSource, ProvisioningEvidence, TrustAnchor, TrustAnchorId,
};
use crate::guardian::boot::MultibootHandoff;
use crate::memmap_norm::{Interval, MAX_OUT};

struct MockVerifier;
impl MockVerifier {
    fn tag(key: &[u8], message: &[u8]) -> [u8; 64] {
        let mut left = std::vec::Vec::new();
        left.extend_from_slice(key);
        left.extend_from_slice(message);
        let mut right = std::vec::Vec::new();
        right.extend_from_slice(message);
        right.extend_from_slice(key);
        let mut output = [0u8; 64];
        output[..32].copy_from_slice(&sha256(&left).unwrap());
        output[32..].copy_from_slice(&sha256(&right).unwrap());
        output
    }
}
impl SignatureVerifier for MockVerifier {
    fn supports(&self, algorithm: SignatureAlgorithm) -> bool {
        algorithm == SignatureAlgorithm::Ed25519
    }
    fn verify(&self, key: &PublicKey, message: &[u8], signature: &Signature) -> Result<()> {
        if ct_eq_bytes(&Self::tag(key.as_bytes(), message), signature.as_bytes()) {
            Ok(())
        } else {
            Err(BootTrustError::InvalidSignature)
        }
    }
}

const ANCHOR_ID: TrustAnchorId = TrustAnchorId::new([0xA3; 16]);
const LOAD: u64 = 0x10_0000;

fn keys() -> (KeyStore, PublicKey) {
    let root = PublicKey::new(
        KeyId::new([0xB3; 16]), SignatureAlgorithm::Ed25519, &[0xE3; 32],
        KeyUsage::TrustAnchorRoot, 1,
    ).unwrap();
    let anchor = TrustAnchor::provision(
        ANCHOR_ID, root,
        ProvisioningEvidence::External(ExternalSource::OfflineCeremony),
    ).unwrap();
    let mut store = KeyStore::new(*anchor.id());
    let signer = PublicKey::new(
        KeyId::new([0x33; 16]), SignatureAlgorithm::Ed25519, &[0x33; 32],
        KeyUsage::ImageSigning, 1,
    ).unwrap();
    let mut statement = [0u8; 192];
    let length = enrollment_statement_bytes(anchor.id(), &signer, &mut statement).unwrap();
    let proof = Signature::from_slice(
        SignatureAlgorithm::Ed25519,
        &MockVerifier::tag(root.as_bytes(), &statement[..length]),
    ).unwrap();
    let enrollment = anchor.authorize_enrollment(&MockVerifier, &signer, &proof).unwrap();
    store.enroll(enrollment).unwrap();
    (store, signer)
}

fn signed_image(bytes: &[u8], signer: &PublicKey) -> ImageDescriptor {
    let params = ImageParams {
        format: ImageFormat::Elf64,
        size: bytes.len() as u64,
        load_addr: LOAD,
        entry_addr: LOAD + 0x20,
        exec_start: LOAD,
        exec_size: bytes.len() as u64,
        identity: ImageIdentity::new([0xA3; 32]),
    };
    let digest = BuiltinDigest.compute(DigestAlgorithm::Sha256, bytes).unwrap();
    let mut statement = [0u8; 192];
    let length = image_statement_bytes(
        params.format.id(), 7, params.size, params.identity.as_bytes(),
        &digest, &mut statement,
    ).unwrap();
    let signature = Signature::from_slice(
        SignatureAlgorithm::Ed25519,
        &MockVerifier::tag(signer.as_bytes(), &statement[..length]),
    ).unwrap();
    let metadata = VerificationMetadata::new()
        .with_digest(digest)
        .with_signature(signature, *signer.id())
        .with_security_version(7);
    ImageDescriptor::new(params, metadata).unwrap()
}

fn strict_config() -> BootSecurityConfig {
    BootSecurityConfig::verified(
        &[ImageFormat::Elf64], &[SignatureAlgorithm::Ed25519],
        &[DigestAlgorithm::Sha256], RecoveryPolicy::Disabled, false, 0,
    ).unwrap()
}

fn image_bytes() -> std::vec::Vec<u8> {
    (0..0x2000).map(|n| (n % 251) as u8).collect()
}

#[test]
fn valid_signed_multiboot_image_yields_bound_token() {
    let bytes = image_bytes();
    let (keys, signer) = keys();
    let image = signed_image(&bytes, &signer);
    let handoff = MultibootHandoff {
        kernel_start: LOAD, kernel_end: LOAD + bytes.len() as u64,
        entry: LOAD + 0x20,
    };
    let mut session = BootTrustSession::new(strict_config()).unwrap();
    let authorization = authorize_multiboot(
        &mut session, &handoff, &image, &bytes, &keys, &BuiltinDigest, &MockVerifier,
    ).unwrap();
    assert_eq!(authorization.identity(), *image.identity());
    assert_eq!(authorization.load_start(), LOAD);
    assert_eq!(authorization.load_end(), LOAD + bytes.len() as u64);
    assert_eq!(authorization.entry(), LOAD + 0x20);
}

#[test]
fn valid_signed_uefi_bootinfo_yields_bound_token() {
    let bytes = image_bytes();
    let (keys, signer) = keys();
    let image = signed_image(&bytes, &signer);
    let info = BootInfo {
        magic: MAGIC, version: VERSION,
        total_size: (SIZE + MEM_REGION_SIZE) as u32,
        arch: ARCH_X86_64, flags: 0, memmap_paddr: 0x8000,
        memmap_count: 1, kernel_phys_start: LOAD,
        kernel_phys_end: LOAD + bytes.len() as u64, kernel_entry: LOAD + 0x20,
        framebuffer_paddr: 0, framebuffer_size: 0, rsdp_paddr: 0,
    };
    let regions = [MemRegion { start: 0x1000, size: 0x8000, kind: 1, _pad: 0 }];
    let mut scratch = [Interval::EMPTY; MAX_OUT];
    let mut session = BootTrustSession::new(strict_config()).unwrap();
    let authorization = authorize_bootinfo(
        &mut session, &info, &regions, &mut scratch, &image, &bytes,
        &keys, &BuiltinDigest, &MockVerifier,
    ).unwrap();
    assert_eq!(authorization.identity(), *image.identity());
    assert_eq!(authorization.entry(), info.kernel_entry);
}

#[test]
fn mismatched_handoff_is_rejected_before_session_verification() {
    let bytes = image_bytes();
    let (keys, signer) = keys();
    let image = signed_image(&bytes, &signer);
    let handoff = MultibootHandoff {
        kernel_start: LOAD, kernel_end: LOAD + bytes.len() as u64,
        entry: LOAD + 0x40,
    };
    let mut session = BootTrustSession::new(strict_config()).unwrap();
    assert!(matches!(
        authorize_multiboot(
            &mut session, &handoff, &image, &bytes, &keys, &BuiltinDigest, &MockVerifier,
        ),
        Err(AuthorizationError::Handoff(_))
    ));
    assert_eq!(session.state(), TrustState::Uninitialized);
}

#[test]
fn measure_only_never_yields_boot_authorization() {
    let bytes = image_bytes();
    let (keys, signer) = keys();
    let image = signed_image(&bytes, &signer);
    let handoff = MultibootHandoff {
        kernel_start: LOAD, kernel_end: LOAD + bytes.len() as u64,
        entry: LOAD + 0x20,
    };
    let config = BootSecurityConfig::measure_only(
        &[ImageFormat::Elf64], &[DigestAlgorithm::Sha256],
    ).unwrap();
    let mut session = BootTrustSession::new(config).unwrap();
    assert_eq!(
        authorize_multiboot(
            &mut session, &handoff, &image, &bytes, &keys, &BuiltinDigest, &MockVerifier,
        ).unwrap_err(),
        AuthorizationError::RestrictedMode
    );
}

#[test]
fn production_fail_closed_verifier_cannot_authorize_image() {
    let bytes = image_bytes();
    let (keys, signer) = keys();
    let image = signed_image(&bytes, &signer);
    let handoff = MultibootHandoff {
        kernel_start: LOAD, kernel_end: LOAD + bytes.len() as u64,
        entry: LOAD + 0x20,
    };
    let mut session = BootTrustSession::new(strict_config()).unwrap();
    let error = authorize_multiboot(
        &mut session, &handoff, &image, &bytes, &keys, &BuiltinDigest,
        &crate::guardian::boot::FailClosedVerifier,
    ).unwrap_err();
    assert!(matches!(error, AuthorizationError::Rejected(BootTrustError::UnsupportedAlgorithm)));
}
