//! GUARDIAN A1 host tests.
//! SPDX-License-Identifier: Apache-2.0
//!
//! EVIDENCE LEVEL: these are HOST tests (std, host threads not used). They do not
//! boot anything.
//!
//! CRYPTOGRAPHY: SHA-256 is tested against NIST/FIPS 180-4 known answers and
//! reference values produced by an independent implementation (Python hashlib).
//! A1 ships NO real signature verifier, so there are no signature test vectors.
//! `MockVerifier` below is a TEST DOUBLE defined only in this `cfg(test)` module:
//! it is NOT a cryptographic signature scheme (anyone who knows the "public key"
//! can forge a tag). It exists to drive the control flow around a verifier
//! (key lookup, revocation, tampered metadata, downgrade). One test asserts it
//! cannot appear in any production source file.

use std::vec::Vec;

use super::boot_config::{BootSecurityConfig, RawBootConfig, RecoveryPolicy};
use super::boot_measurement::{MAX_MEASUREMENTS, MeasuredResult, MeasurementEvent, MeasurementLog};
use super::digest::{
    BuiltinDigest, Digest, DigestAlgorithm, DigestProvider, MAX_DIGEST_LEN, ct_eq_bytes, sha256,
};
use super::error::{BootTrustError as E, Result};
use super::handoff::{MultibootHandoff, validate_bootinfo_handoff, validate_multiboot_handoff};
use super::image::{
    ImageDescriptor, ImageFormat, ImageIdentity, ImageParams, VerificationMetadata,
};
use super::image_verify::{
    ALL_STAGES, STAGE_DIGEST, VerificationOutcome, VerificationReport, verify_image,
};
use super::integrity;
use super::key_store::{KeyStore, MAX_KEYS};
use super::policy::{
    BootDecision, BootPolicy, BootTrustSession, Directive, EnforcementMode, RECORDS_PER_EVALUATION,
};
use super::public_key::{KeyId, KeyUsage, PublicKey, TrustStatus};
use super::signature::{
    FailClosedVerifier, Signature, SignatureAlgorithm, SignatureVerifier, image_statement_bytes,
    verify_signature,
};
use super::trust::{TrustMachine, TrustState, is_valid_transition};
use super::trust_anchor::{
    ExternalSource, MAX_TRUST_ANCHORS, ProvisioningEvidence, TrustAnchor, TrustAnchorId,
    TrustAnchorRegistry, enrollment_statement_bytes,
};
use super::validation;
use crate::bootinfo::{
    ARCH_X86_64, BootInfo, FLAG_ACPI_RSDP, FLAG_FRAMEBUFFER, MAGIC, MEM_REGION_SIZE, MemRegion,
    SIZE, VERSION,
};
use crate::memmap_norm::{Interval, MAX_OUT};

// ---------------------------------------------------------------------------
// Test double and fixtures
// ---------------------------------------------------------------------------

/// TEST DOUBLE ONLY. Not cryptography. See the module documentation.
struct MockVerifier;

impl MockVerifier {
    fn tag(key: &[u8], msg: &[u8]) -> [u8; 64] {
        let mut a = Vec::new();
        a.extend_from_slice(key);
        a.extend_from_slice(msg);
        let mut b = Vec::new();
        b.extend_from_slice(msg);
        b.extend_from_slice(key);
        let mut out = [0u8; 64];
        out[..32].copy_from_slice(&sha256(&a).unwrap());
        out[32..].copy_from_slice(&sha256(&b).unwrap());
        out
    }
}

impl SignatureVerifier for MockVerifier {
    fn supports(&self, alg: SignatureAlgorithm) -> bool {
        alg == SignatureAlgorithm::Ed25519
    }

    fn verify(&self, key: &PublicKey, message: &[u8], signature: &Signature) -> Result<()> {
        if ct_eq_bytes(&Self::tag(key.as_bytes(), message), signature.as_bytes()) {
            Ok(())
        } else {
            Err(E::InvalidSignature)
        }
    }
}

const ANCHOR_ID: TrustAnchorId = TrustAnchorId::new([0xA1; 16]);
const LOAD: u64 = 0x10_0000;

fn hex32(s: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    assert_eq!(s.len(), 64);
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap();
    }
    out
}

fn root_key() -> PublicKey {
    PublicKey::new(
        KeyId::new([0xB0; 16]),
        SignatureAlgorithm::Ed25519,
        &[0xEE; 32],
        KeyUsage::TrustAnchorRoot,
        1,
    )
    .unwrap()
}

fn signing_key(n: u8) -> PublicKey {
    PublicKey::new(
        KeyId::new([n; 16]),
        SignatureAlgorithm::Ed25519,
        &[n; 32],
        KeyUsage::ImageSigning,
        1,
    )
    .unwrap()
}

fn anchor() -> TrustAnchor {
    TrustAnchor::provision(
        ANCHOR_ID,
        root_key(),
        ProvisioningEvidence::External(ExternalSource::OfflineCeremony),
    )
    .unwrap()
}

fn enroll(anchor: &TrustAnchor, store: &mut KeyStore, key: PublicKey) -> Result<()> {
    let mut buf = [0u8; 192];
    let n = enrollment_statement_bytes(anchor.id(), &key, &mut buf)?;
    let proof = Signature::from_slice(
        SignatureAlgorithm::Ed25519,
        &MockVerifier::tag(root_key().as_bytes(), &buf[..n]),
    )?;
    let token = anchor.authorize_enrollment(&MockVerifier, &key, &proof)?;
    store.enroll(token)
}

fn image_bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

fn params(size: u64) -> ImageParams {
    ImageParams {
        format: ImageFormat::Elf64,
        size,
        load_addr: LOAD,
        entry_addr: LOAD + 0x20,
        exec_start: LOAD,
        exec_size: size,
        identity: ImageIdentity::new([0x42; 32]),
    }
}

fn statement(p: &ImageParams, sv: u32, digest: &Digest) -> ([u8; 192], usize) {
    let mut buf = [0u8; 192];
    let n = image_statement_bytes(
        p.format.id(),
        sv,
        p.size,
        p.identity.as_bytes(),
        digest,
        &mut buf,
    )
    .unwrap();
    (buf, n)
}

fn sign(key: &PublicKey, p: &ImageParams, sv: u32, digest: &Digest) -> Signature {
    let (buf, n) = statement(p, sv, digest);
    Signature::from_slice(
        SignatureAlgorithm::Ed25519,
        &MockVerifier::tag(key.as_bytes(), &buf[..n]),
    )
    .unwrap()
}

fn signed_desc(bytes: &[u8], key: &PublicKey, sv: u32) -> ImageDescriptor {
    let p = params(bytes.len() as u64);
    let digest = BuiltinDigest
        .compute(DigestAlgorithm::Sha256, bytes)
        .unwrap();
    let sig = sign(key, &p, sv, &digest);
    let meta = VerificationMetadata::new()
        .with_digest(digest)
        .with_signature(sig, *key.id())
        .with_security_version(sv);
    ImageDescriptor::new(p, meta).unwrap()
}

fn cfg(recovery: RecoveryPolicy) -> BootSecurityConfig {
    BootSecurityConfig::verified(
        &[ImageFormat::Elf64, ImageFormat::FlatBinary],
        &[SignatureAlgorithm::Ed25519],
        &[DigestAlgorithm::Sha256],
        recovery,
        false,
        0,
    )
    .unwrap()
}

struct World {
    keys: KeyStore,
    key: PublicKey,
    bytes: Vec<u8>,
    desc: ImageDescriptor,
}

fn world() -> World {
    let a = anchor();
    let mut keys = KeyStore::new(*a.id());
    let key = signing_key(0x21);
    enroll(&a, &mut keys, key).unwrap();
    let bytes = image_bytes(0x2000);
    let desc = signed_desc(&bytes, &key, 3);
    World {
        keys,
        key,
        bytes,
        desc,
    }
}

fn failure(report: &VerificationReport) -> E {
    match report.outcome() {
        VerificationOutcome::Failed(e) => e,
        other => panic!("expected failure, got {other:?}"),
    }
}

fn verify(
    w: &World,
    desc: &ImageDescriptor,
    bytes: &[u8],
    c: &BootSecurityConfig,
) -> VerificationReport {
    verify_image(desc, bytes, c, &w.keys, &BuiltinDigest, &MockVerifier)
}

// ---------------------------------------------------------------------------
// Digest
// ---------------------------------------------------------------------------

#[test]
fn sha256_known_answers() {
    assert_eq!(
        sha256(b"").unwrap(),
        hex32("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
    );
    assert_eq!(
        sha256(b"abc").unwrap(),
        hex32("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    assert_eq!(
        sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq").unwrap(),
        hex32("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
    );
    let million = std::vec![b'a'; 1_000_000];
    assert_eq!(
        sha256(&million).unwrap(),
        hex32("cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0")
    );
}

#[test]
fn sha256_padding_boundaries_match_reference() {
    // Reference values from Python hashlib for bytes (i % 251).
    let cases: [(usize, &str); 12] = [
        (
            1,
            "6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d",
        ),
        (
            55,
            "463eb28e72f82e0a96c0a4cc53690c571281131f672aa229e0d45ae59b598b59",
        ),
        (
            56,
            "da2ae4d6b36748f2a318f23e7ab1dfdf45acdc9d049bd80e59de82a60895f562",
        ),
        (
            63,
            "29af2686fd53374a36b0846694cc342177e428d1647515f078784d69cdb9e488",
        ),
        (
            64,
            "fdeab9acf3710362bd2658cdc9a29e8f9c757fcf9811603a8c447cd1d9151108",
        ),
        (
            65,
            "4bfd2c8b6f1eec7a2afeb48b934ee4b2694182027e6d0fc075074f2fabb31781",
        ),
        (
            119,
            "da18797ed7c3a777f0847f429724a2d8cd5138e6ed2895c3fa1a6d39d18f7ec6",
        ),
        (
            120,
            "f52b23db1fbb6ded89ef42a23ce0c8922c45f25c50b568a93bf1c075420bbb7c",
        ),
        (
            127,
            "92ca0fa6651ee2f97b884b7246a562fa71250fedefe5ebf270d31c546bfea976",
        ),
        (
            128,
            "471fb943aa23c511f6f72f8d1652d9c880cfa392ad80503120547703e56a2be5",
        ),
        (
            129,
            "5099c6a56203f9687f7d33f4bfdf576d31dc91f6b695ecea38b2770c87631135",
        ),
        (
            1000,
            "4e4c294b331f7a2099a379bec34b9f9fc03dc46ab465d998f4d683da53487e6d",
        ),
    ];
    for (len, want) in cases {
        assert_eq!(sha256(&image_bytes(len)).unwrap(), hex32(want), "len {len}");
    }
}

#[test]
fn malformed_digest_is_rejected() {
    assert_eq!(
        Digest::from_slice(DigestAlgorithm::Sha256, &[0u8; 31]).unwrap_err(),
        E::InvalidDigest
    );
    assert_eq!(
        Digest::from_slice(DigestAlgorithm::Sha256, &[0u8; 33]).unwrap_err(),
        E::InvalidDigest
    );
    assert_eq!(
        Digest::from_slice(DigestAlgorithm::Sha384, &[0u8; 32]).unwrap_err(),
        E::InvalidDigest
    );
    assert_eq!(
        validation::validate_digest_metadata(DigestAlgorithm::Sha512, 32).unwrap_err(),
        E::InvalidDigest
    );
    assert_eq!(
        validation::validate_digest_metadata(DigestAlgorithm::Sha512, MAX_DIGEST_LEN),
        Ok(())
    );
}

#[test]
fn digest_algorithm_ids_are_strict() {
    assert_eq!(DigestAlgorithm::from_id(1), Ok(DigestAlgorithm::Sha256));
    assert_eq!(
        DigestAlgorithm::from_id(0).unwrap_err(),
        E::UnsupportedAlgorithm
    );
    assert_eq!(
        DigestAlgorithm::from_id(4).unwrap_err(),
        E::UnsupportedAlgorithm
    );
    assert_eq!(
        DigestAlgorithm::from_id(255).unwrap_err(),
        E::UnsupportedAlgorithm
    );
}

#[test]
fn unimplemented_digest_algorithms_fail_closed() {
    assert!(BuiltinDigest.supports(DigestAlgorithm::Sha256));
    assert!(!BuiltinDigest.supports(DigestAlgorithm::Sha384));
    assert!(!BuiltinDigest.supports(DigestAlgorithm::Sha512));
    assert_eq!(
        BuiltinDigest
            .compute(DigestAlgorithm::Sha384, b"x")
            .unwrap_err(),
        E::UnsupportedAlgorithm
    );
    assert_eq!(
        integrity::measure(b"x", DigestAlgorithm::Sha512, &BuiltinDigest).unwrap_err(),
        E::UnsupportedAlgorithm
    );
}

#[test]
fn constant_time_comparison_semantics() {
    let a = BuiltinDigest
        .compute(DigestAlgorithm::Sha256, b"a")
        .unwrap();
    let a2 = BuiltinDigest
        .compute(DigestAlgorithm::Sha256, b"a")
        .unwrap();
    let b = BuiltinDigest
        .compute(DigestAlgorithm::Sha256, b"b")
        .unwrap();
    assert!(a.ct_eq(&a2));
    assert!(!a.ct_eq(&b));
    // Same bytes, different algorithm tag: never equal.
    let wide = Digest::from_slice(DigestAlgorithm::Sha384, &[1u8; 48]).unwrap();
    let wide2 = Digest::from_slice(DigestAlgorithm::Sha512, &[1u8; 64]).unwrap();
    assert!(!wide.ct_eq(&wide2));
    assert!(ct_eq_bytes(&[1, 2, 3], &[1, 2, 3]));
    assert!(!ct_eq_bytes(&[1, 2, 3], &[1, 2, 4]));
    assert!(!ct_eq_bytes(&[1, 2, 3], &[1, 2]));
    // A difference in only the last byte, and only the first, are both caught.
    let mut x = [7u8; 32];
    let y = [7u8; 32];
    x[31] ^= 1;
    assert!(!ct_eq_bytes(&x, &y));
    x[31] ^= 1;
    x[0] ^= 0x80;
    assert!(!ct_eq_bytes(&x, &y));
}

// ---------------------------------------------------------------------------
// Validation helpers
// ---------------------------------------------------------------------------

#[test]
fn validation_ranges_sizes_alignment_entry() {
    assert_eq!(
        validation::validate_range(0x1000, 0x10),
        Ok((0x1000, 0x1010))
    );
    assert_eq!(
        validation::validate_range(0x1000, 0).unwrap_err(),
        E::InvalidImageRange
    );
    assert_eq!(
        validation::validate_range(u64::MAX, 2).unwrap_err(),
        E::AddressOverflow
    );
    assert_eq!(
        validation::validate_range(u64::MAX - 1, 1),
        Ok((u64::MAX - 1, u64::MAX))
    );
    assert_eq!(validation::validate_size(0).unwrap_err(), E::InvalidImage);
    assert_eq!(
        validation::validate_size(validation::MAX_IMAGE_SIZE + 1).unwrap_err(),
        E::InvalidImage
    );
    assert_eq!(
        validation::validate_size(validation::MAX_IMAGE_SIZE),
        Ok(())
    );
    assert_eq!(validation::validate_alignment(0x2000, 0x1000), Ok(()));
    assert_eq!(
        validation::validate_alignment(0x2001, 0x1000).unwrap_err(),
        E::InvalidImage
    );
    assert_eq!(
        validation::validate_alignment(0x2000, 0).unwrap_err(),
        E::InvalidImage
    );
    assert_eq!(
        validation::validate_alignment(0x2000, 3).unwrap_err(),
        E::InvalidImage
    );
    assert_eq!(validation::validate_entry_point(0x10, 0x10, 0x20), Ok(()));
    assert_eq!(validation::validate_entry_point(0x1f, 0x10, 0x20), Ok(()));
    assert_eq!(
        validation::validate_entry_point(0x20, 0x10, 0x20).unwrap_err(),
        E::InvalidEntryPoint
    );
    assert_eq!(
        validation::validate_entry_point(0x0f, 0x10, 0x20).unwrap_err(),
        E::InvalidEntryPoint
    );
    assert_eq!(
        validation::validate_entry_point(0x10, 0x20, 0x10).unwrap_err(),
        E::InvalidImageRange
    );
    assert!(validation::range_within((0x10, 0x20), (0x10, 0x20)));
    assert!(!validation::range_within((0x10, 0x21), (0x10, 0x20)));
    assert!(!validation::range_within((0x0f, 0x20), (0x10, 0x20)));
    assert!(validation::ranges_overlap((0, 10), (9, 20)));
    assert!(!validation::ranges_overlap((0, 10), (10, 20)));
}

#[test]
fn validation_key_id_and_metadata() {
    assert_eq!(
        validation::validate_key_id(&KeyId::new([0; 16])).unwrap_err(),
        E::InvalidKey
    );
    assert_eq!(validation::validate_key_id(&KeyId::new([1; 16])), Ok(()));
    assert_eq!(
        validation::validate_signature_metadata(SignatureAlgorithm::Ed25519, 63).unwrap_err(),
        E::InvalidSignature
    );
    assert_eq!(
        validation::validate_signature_metadata(SignatureAlgorithm::Ed25519, 64),
        Ok(())
    );
    assert_eq!(
        validation::validate_config(&BootSecurityConfig::default()).unwrap_err(),
        E::InvalidBootConfig
    );
}

// ---------------------------------------------------------------------------
// Image descriptor
// ---------------------------------------------------------------------------

#[test]
fn valid_descriptor_is_accepted() {
    let d = ImageDescriptor::new(params(0x2000), VerificationMetadata::new()).unwrap();
    assert_eq!(d.size(), 0x2000);
    assert_eq!(d.load_addr(), LOAD);
    assert_eq!(d.load_end(), LOAD + 0x2000);
    assert_eq!(d.exec_end(), LOAD + 0x2000);
    assert_eq!(d.entry(), LOAD + 0x20);
    assert_eq!(d.revalidate(), Ok(()));
}

#[test]
fn invalid_descriptors_are_rejected() {
    let m = VerificationMetadata::new();
    let mut p = params(0x2000);
    p.size = 0;
    assert_eq!(ImageDescriptor::new(p, m).unwrap_err(), E::InvalidImage);

    let mut p = params(0x2000);
    p.size = validation::MAX_IMAGE_SIZE + 1;
    assert_eq!(ImageDescriptor::new(p, m).unwrap_err(), E::InvalidImage);

    let mut p = params(0x2000);
    p.load_addr = LOAD + 1;
    assert_eq!(ImageDescriptor::new(p, m).unwrap_err(), E::InvalidImage);

    // Executable region empty.
    let mut p = params(0x2000);
    p.exec_size = 0;
    assert_eq!(
        ImageDescriptor::new(p, m).unwrap_err(),
        E::InvalidImageRange
    );

    // Executable region begins before the image.
    let mut p = params(0x2000);
    p.exec_start = LOAD - 0x1000;
    p.exec_size = 0x1000;
    p.entry_addr = LOAD - 0x1000;
    assert_eq!(
        ImageDescriptor::new(p, m).unwrap_err(),
        E::InvalidImageRange
    );

    // Executable region runs past the end of the image (invalid boundary).
    let mut p = params(0x2000);
    p.exec_size = 0x2001;
    assert_eq!(
        ImageDescriptor::new(p, m).unwrap_err(),
        E::InvalidImageRange
    );
}

#[test]
fn entry_point_outside_image_is_rejected() {
    let m = VerificationMetadata::new();
    for entry in [0u64, LOAD - 1, LOAD + 0x2000, LOAD + 0x2001, u64::MAX] {
        let mut p = params(0x2000);
        p.entry_addr = entry;
        assert_eq!(
            ImageDescriptor::new(p, m).unwrap_err(),
            E::InvalidEntryPoint,
            "{entry:#x}"
        );
    }
    // Entry outside the executable region but inside the image.
    let mut p = params(0x2000);
    p.exec_start = LOAD + 0x1000;
    p.exec_size = 0x1000;
    p.entry_addr = LOAD + 0x10;
    assert_eq!(
        ImageDescriptor::new(p, m).unwrap_err(),
        E::InvalidEntryPoint
    );
    // Last valid byte.
    let mut p = params(0x2000);
    p.entry_addr = LOAD + 0x1fff;
    assert!(ImageDescriptor::new(p, m).is_ok());
}

#[test]
fn address_overflow_is_rejected() {
    let m = VerificationMetadata::new();
    // Load range overflows u64 (alignment satisfied).
    let mut p = params(0x2000);
    p.load_addr = u64::MAX - 0xFFF;
    assert_eq!(ImageDescriptor::new(p, m).unwrap_err(), E::AddressOverflow);
    // Executable range overflows u64 while load range does not.
    let mut p = params(0x2000);
    p.exec_start = u64::MAX - 1;
    p.exec_size = 0x10;
    assert_eq!(ImageDescriptor::new(p, m).unwrap_err(), E::AddressOverflow);
}

#[test]
fn unknown_image_format_ids_are_rejected() {
    assert_eq!(ImageFormat::from_id(1), Ok(ImageFormat::Elf64));
    assert_eq!(ImageFormat::from_id(2), Ok(ImageFormat::FlatBinary));
    assert_eq!(ImageFormat::from_id(0).unwrap_err(), E::UnsupportedFormat);
    assert_eq!(ImageFormat::from_id(3).unwrap_err(), E::UnsupportedFormat);
}

#[test]
fn descriptor_must_match_supplied_bytes() {
    let w = world();
    assert_eq!(integrity::check_descriptor(&w.desc, &w.bytes), Ok(()));
    assert_eq!(
        integrity::check_descriptor(&w.desc, &w.bytes[..w.bytes.len() - 1]).unwrap_err(),
        E::InvalidImage
    );
    let mut longer = w.bytes.clone();
    longer.push(0);
    assert_eq!(
        integrity::check_descriptor(&w.desc, &longer).unwrap_err(),
        E::InvalidImage
    );
    assert_eq!(
        integrity::check_descriptor(&w.desc, &[]).unwrap_err(),
        E::InvalidImage
    );
}

// ---------------------------------------------------------------------------
// Public keys, key store, trust anchors
// ---------------------------------------------------------------------------

#[test]
fn malformed_public_keys_are_rejected() {
    let id = KeyId::new([5; 16]);
    let ed = SignatureAlgorithm::Ed25519;
    let usage = KeyUsage::ImageSigning;
    assert_eq!(
        PublicKey::new(KeyId::new([0; 16]), ed, &[1; 32], usage, 1).unwrap_err(),
        E::InvalidKey
    );
    assert_eq!(
        PublicKey::new(id, ed, &[1; 31], usage, 1).unwrap_err(),
        E::InvalidKey
    );
    assert_eq!(
        PublicKey::new(id, ed, &[1; 33], usage, 1).unwrap_err(),
        E::InvalidKey
    );
    assert_eq!(
        PublicKey::new(id, ed, &[0; 32], usage, 1).unwrap_err(),
        E::InvalidKey
    );
    assert_eq!(
        PublicKey::new(id, ed, &[1; 32], usage, 0).unwrap_err(),
        E::InvalidKey
    );
    let p256 = SignatureAlgorithm::EcdsaP256Sha256;
    assert_eq!(
        PublicKey::new(id, p256, &[2; 65], usage, 1).unwrap_err(),
        E::InvalidKey
    );
    let mut point = [2u8; 65];
    point[0] = 0x04;
    assert!(PublicKey::new(id, p256, &point, usage, 1).is_ok());
    // New keys are never trusted.
    assert_eq!(signing_key(9).status(), TrustStatus::Untrusted);
}

#[test]
fn unknown_signature_algorithm_ids_are_rejected() {
    assert_eq!(
        SignatureAlgorithm::from_id(1),
        Ok(SignatureAlgorithm::Ed25519)
    );
    assert_eq!(
        SignatureAlgorithm::from_id(2),
        Ok(SignatureAlgorithm::EcdsaP256Sha256)
    );
    assert_eq!(
        SignatureAlgorithm::from_id(0).unwrap_err(),
        E::UnsupportedAlgorithm
    );
    assert_eq!(
        SignatureAlgorithm::from_id(3).unwrap_err(),
        E::UnsupportedAlgorithm
    );
    assert_eq!(
        SignatureAlgorithm::from_id(255).unwrap_err(),
        E::UnsupportedAlgorithm
    );
}

#[test]
fn malformed_signatures_are_rejected() {
    let ed = SignatureAlgorithm::Ed25519;
    assert_eq!(
        Signature::from_slice(ed, &[0; 63]).unwrap_err(),
        E::InvalidSignature
    );
    assert_eq!(
        Signature::from_slice(ed, &[0; 65]).unwrap_err(),
        E::InvalidSignature
    );
    assert_eq!(
        Signature::from_slice(ed, &[]).unwrap_err(),
        E::InvalidSignature
    );
    assert!(Signature::from_slice(ed, &[0; 64]).is_ok());
}

#[test]
fn key_store_enrolls_only_authorised_keys() {
    let a = anchor();
    let mut store = KeyStore::new(*a.id());
    assert!(store.is_empty());
    let key = signing_key(0x31);
    enroll(&a, &mut store, key).unwrap();
    assert_eq!(store.len(), 1);
    assert_eq!(
        store.lookup_trusted(key.id()).unwrap().status(),
        TrustStatus::Trusted
    );
    // Deterministic lookup.
    assert_eq!(store.lookup(key.id()).unwrap().as_bytes(), key.as_bytes());
    assert_eq!(
        store.lookup(&KeyId::new([0x99; 16])).unwrap_err(),
        E::UnknownKey
    );
    assert_eq!(
        store.lookup_trusted(&KeyId::new([0x99; 16])).unwrap_err(),
        E::UnknownKey
    );
}

#[test]
fn forged_enrollment_proof_is_unauthorized() {
    let a = anchor();
    let key = signing_key(0x32);
    let forged = Signature::from_slice(SignatureAlgorithm::Ed25519, &[0x55; 64]).unwrap();
    assert_eq!(
        a.authorize_enrollment(&MockVerifier, &key, &forged)
            .unwrap_err(),
        E::Unauthorized
    );
}

#[test]
fn production_verifier_cannot_enroll_any_key() {
    let a = anchor();
    let key = signing_key(0x33);
    let proof = Signature::from_slice(SignatureAlgorithm::Ed25519, &[0x55; 64]).unwrap();
    assert_eq!(
        a.authorize_enrollment(&FailClosedVerifier, &key, &proof)
            .unwrap_err(),
        E::UnsupportedAlgorithm
    );
}

#[test]
fn enrollment_proof_for_another_key_cannot_be_reused() {
    let a = anchor();
    let k1 = signing_key(0x34);
    let k2 = signing_key(0x35);
    let mut buf = [0u8; 192];
    let n = enrollment_statement_bytes(a.id(), &k1, &mut buf).unwrap();
    let proof_for_k1 = Signature::from_slice(
        SignatureAlgorithm::Ed25519,
        &MockVerifier::tag(root_key().as_bytes(), &buf[..n]),
    )
    .unwrap();
    assert!(
        a.authorize_enrollment(&MockVerifier, &k1, &proof_for_k1)
            .is_ok()
    );
    assert_eq!(
        a.authorize_enrollment(&MockVerifier, &k2, &proof_for_k1)
            .unwrap_err(),
        E::Unauthorized
    );
}

#[test]
fn key_substitution_through_enrollment_is_impossible() {
    // The token carries the key the anchor authorised; the store has no
    // parameter through which a different key could be substituted.
    let a = anchor();
    let mut store = KeyStore::new(*a.id());
    let authorised = signing_key(0x36);
    enroll(&a, &mut store, authorised).unwrap();
    assert_eq!(
        store.lookup(authorised.id()).unwrap().as_bytes(),
        &[0x36; 32]
    );
}

#[test]
fn token_from_a_different_anchor_is_rejected_by_the_store() {
    let a = anchor();
    let other_id = TrustAnchorId::new([0xA2; 16]);
    let mut store = KeyStore::new(other_id);
    let key = signing_key(0x37);
    let mut buf = [0u8; 192];
    let n = enrollment_statement_bytes(a.id(), &key, &mut buf).unwrap();
    let proof = Signature::from_slice(
        SignatureAlgorithm::Ed25519,
        &MockVerifier::tag(root_key().as_bytes(), &buf[..n]),
    )
    .unwrap();
    let token = a.authorize_enrollment(&MockVerifier, &key, &proof).unwrap();
    assert_eq!(store.enroll(token).unwrap_err(), E::Unauthorized);
    assert!(store.is_empty());
}

#[test]
fn duplicate_keys_are_rejected() {
    let a = anchor();
    let mut store = KeyStore::new(*a.id());
    let key = signing_key(0x41);
    enroll(&a, &mut store, key).unwrap();
    assert_eq!(enroll(&a, &mut store, key).unwrap_err(), E::DuplicateKey);
    // Same key material under a different id.
    let alias = PublicKey::new(
        KeyId::new([0x42; 16]),
        SignatureAlgorithm::Ed25519,
        &[0x41; 32],
        KeyUsage::ImageSigning,
        1,
    )
    .unwrap();
    assert_eq!(enroll(&a, &mut store, alias).unwrap_err(), E::DuplicateKey);
    // Same id, different material: no replacement.
    let replacement = PublicKey::new(
        *key.id(),
        SignatureAlgorithm::Ed25519,
        &[0x77; 32],
        KeyUsage::ImageSigning,
        2,
    )
    .unwrap();
    assert_eq!(
        enroll(&a, &mut store, replacement).unwrap_err(),
        E::DuplicateKey
    );
    assert_eq!(store.len(), 1);
    assert_eq!(store.lookup(key.id()).unwrap().as_bytes(), &[0x41; 32]);
}

#[test]
fn key_store_capacity_is_bounded() {
    let a = anchor();
    let mut store = KeyStore::new(*a.id());
    for i in 0..MAX_KEYS {
        enroll(&a, &mut store, signing_key(0x50 + i as u8)).unwrap();
    }
    assert_eq!(store.len(), MAX_KEYS);
    assert_eq!(
        enroll(&a, &mut store, signing_key(0x50 + MAX_KEYS as u8)).unwrap_err(),
        E::CapacityExhausted
    );
    assert_eq!(store.len(), MAX_KEYS);
}

#[test]
fn revoked_key_is_rejected_and_cannot_be_re_enrolled() {
    let a = anchor();
    let mut store = KeyStore::new(*a.id());
    let key = signing_key(0x61);
    enroll(&a, &mut store, key).unwrap();
    store.revoke(key.id()).unwrap();
    assert_eq!(store.lookup_trusted(key.id()).unwrap_err(), E::RevokedKey);
    assert_eq!(
        store.lookup(key.id()).unwrap().status(),
        TrustStatus::Revoked
    );
    // Revocation is idempotent and permanent.
    store.revoke(key.id()).unwrap();
    assert_eq!(enroll(&a, &mut store, key).unwrap_err(), E::DuplicateKey);
    assert_eq!(store.lookup_trusted(key.id()).unwrap_err(), E::RevokedKey);
    assert_eq!(
        store.revoke(&KeyId::new([0x98; 16])).unwrap_err(),
        E::UnknownKey
    );
}

#[test]
fn trust_anchor_provisioning_rules() {
    let key = root_key();
    assert_eq!(
        TrustAnchor::provision(ANCHOR_ID, key, ProvisioningEvidence::None).unwrap_err(),
        E::InvalidTrustAnchor
    );
    // A key embedded in the kernel image is not trusted for that reason alone.
    assert_eq!(
        TrustAnchor::provision(ANCHOR_ID, key, ProvisioningEvidence::EmbeddedInKernelImage)
            .unwrap_err(),
        E::UntrustedKey
    );
    let ext = ProvisioningEvidence::External(ExternalSource::VerifiedBootloader);
    assert_eq!(
        TrustAnchor::provision(TrustAnchorId::new([0; 16]), key, ext).unwrap_err(),
        E::InvalidTrustAnchor
    );
    // A signing key cannot be a root.
    assert_eq!(
        TrustAnchor::provision(ANCHOR_ID, signing_key(7), ext).unwrap_err(),
        E::InvalidTrustAnchor
    );
    let a = TrustAnchor::provision(ANCHOR_ID, key, ext).unwrap();
    assert!(a.is_active());
    assert_eq!(a.source(), ExternalSource::VerifiedBootloader);
}

#[test]
fn duplicate_trust_anchor_is_rejected() {
    let mut reg = TrustAnchorRegistry::new();
    assert!(reg.is_empty());
    reg.register(anchor()).unwrap();
    // Same anchor id.
    assert_eq!(reg.register(anchor()).unwrap_err(), E::DuplicateTrustAnchor);
    // Different anchor id, same root key id.
    let ext = ProvisioningEvidence::External(ExternalSource::OfflineCeremony);
    let same_key_id =
        TrustAnchor::provision(TrustAnchorId::new([0xA9; 16]), root_key(), ext).unwrap();
    assert_eq!(
        reg.register(same_key_id).unwrap_err(),
        E::DuplicateTrustAnchor
    );
    // Different anchor id and key id, same key material.
    let same_material = PublicKey::new(
        KeyId::new([0xB9; 16]),
        SignatureAlgorithm::Ed25519,
        &[0xEE; 32],
        KeyUsage::TrustAnchorRoot,
        1,
    )
    .unwrap();
    let dup = TrustAnchor::provision(TrustAnchorId::new([0xA8; 16]), same_material, ext).unwrap();
    assert_eq!(reg.register(dup).unwrap_err(), E::DuplicateTrustAnchor);
    assert_eq!(reg.len(), 1);
    assert!(reg.get(&ANCHOR_ID).is_some());
}

#[test]
fn trust_anchor_registry_is_bounded_and_revocation_is_enforced() {
    let ext = ProvisioningEvidence::External(ExternalSource::VerifiedFirmware);
    let mut reg = TrustAnchorRegistry::new();
    for i in 1..=MAX_TRUST_ANCHORS as u8 {
        let k = PublicKey::new(
            KeyId::new([0xC0 + i; 16]),
            SignatureAlgorithm::Ed25519,
            &[0xD0 + i; 32],
            KeyUsage::TrustAnchorRoot,
            1,
        )
        .unwrap();
        reg.register(TrustAnchor::provision(TrustAnchorId::new([i; 16]), k, ext).unwrap())
            .unwrap();
    }
    let extra_key = PublicKey::new(
        KeyId::new([0xCF; 16]),
        SignatureAlgorithm::Ed25519,
        &[0xDF; 32],
        KeyUsage::TrustAnchorRoot,
        1,
    )
    .unwrap();
    let extra = TrustAnchor::provision(TrustAnchorId::new([0x0F; 16]), extra_key, ext).unwrap();
    assert_eq!(reg.register(extra).unwrap_err(), E::CapacityExhausted);
    assert_eq!(reg.len(), MAX_TRUST_ANCHORS);

    let id = TrustAnchorId::new([1; 16]);
    reg.revoke(&id).unwrap();
    assert!(!reg.get(&id).unwrap().is_active());
    assert_eq!(
        reg.revoke(&TrustAnchorId::new([0x77; 16])).unwrap_err(),
        E::InvalidTrustAnchor
    );
}

#[test]
fn revoked_anchor_cannot_authorise_enrollment() {
    let mut a = anchor();
    let key = signing_key(0x71);
    let mut buf = [0u8; 192];
    let n = enrollment_statement_bytes(a.id(), &key, &mut buf).unwrap();
    let proof = Signature::from_slice(
        SignatureAlgorithm::Ed25519,
        &MockVerifier::tag(root_key().as_bytes(), &buf[..n]),
    )
    .unwrap();
    a.revoke();
    assert_eq!(
        a.authorize_enrollment(&MockVerifier, &key, &proof)
            .unwrap_err(),
        E::InvalidTrustAnchor
    );
}

// ---------------------------------------------------------------------------
// verify_signature building block
// ---------------------------------------------------------------------------

#[test]
fn verify_signature_checks_trust_usage_and_compatibility() {
    let msg = b"message";
    let mut key = signing_key(0x81);
    let sig = Signature::from_slice(
        SignatureAlgorithm::Ed25519,
        &MockVerifier::tag(key.as_bytes(), msg),
    )
    .unwrap();

    // Untrusted key: never reaches the verifier.
    assert_eq!(
        verify_signature(&MockVerifier, &key, KeyUsage::ImageSigning, &sig, msg).unwrap_err(),
        E::UntrustedKey
    );
    key.set_status(TrustStatus::Trusted);
    assert_eq!(
        verify_signature(&MockVerifier, &key, KeyUsage::ImageSigning, &sig, msg),
        Ok(())
    );
    // Wrong usage requested.
    assert_eq!(
        verify_signature(&MockVerifier, &key, KeyUsage::TrustAnchorRoot, &sig, msg).unwrap_err(),
        E::UntrustedKey
    );
    // Wrong message.
    assert_eq!(
        verify_signature(&MockVerifier, &key, KeyUsage::ImageSigning, &sig, b"other").unwrap_err(),
        E::InvalidSignature
    );
    // Revoked.
    key.set_status(TrustStatus::Revoked);
    assert_eq!(
        verify_signature(&MockVerifier, &key, KeyUsage::ImageSigning, &sig, msg).unwrap_err(),
        E::RevokedKey
    );
}

#[test]
fn unsupported_and_mismatched_signature_algorithms_are_rejected() {
    let msg = b"m";
    let mut point = [3u8; 65];
    point[0] = 0x04;
    let mut p256_key = PublicKey::new(
        KeyId::new([0x82; 16]),
        SignatureAlgorithm::EcdsaP256Sha256,
        &point,
        KeyUsage::ImageSigning,
        1,
    )
    .unwrap();
    p256_key.set_status(TrustStatus::Trusted);
    let p256_sig = Signature::from_slice(SignatureAlgorithm::EcdsaP256Sha256, &[9; 64]).unwrap();
    // The verifier has no P-256 implementation: reject, never guess.
    assert_eq!(
        verify_signature(
            &MockVerifier,
            &p256_key,
            KeyUsage::ImageSigning,
            &p256_sig,
            msg
        )
        .unwrap_err(),
        E::UnsupportedAlgorithm
    );
    // Algorithm mismatch between key and signature.
    let mut ed_key = signing_key(0x83);
    ed_key.set_status(TrustStatus::Trusted);
    assert_eq!(
        verify_signature(
            &MockVerifier,
            &ed_key,
            KeyUsage::ImageSigning,
            &p256_sig,
            msg
        )
        .unwrap_err(),
        E::InvalidSignature
    );
    // The production verifier supports nothing, whatever the inputs.
    let ed_sig = Signature::from_slice(SignatureAlgorithm::Ed25519, &[1; 64]).unwrap();
    assert!(!FailClosedVerifier.supports(SignatureAlgorithm::Ed25519));
    assert!(!FailClosedVerifier.supports(SignatureAlgorithm::EcdsaP256Sha256));
    assert_eq!(
        verify_signature(
            &FailClosedVerifier,
            &ed_key,
            KeyUsage::ImageSigning,
            &ed_sig,
            msg
        )
        .unwrap_err(),
        E::UnsupportedAlgorithm
    );
}

// ---------------------------------------------------------------------------
// Boot configuration
// ---------------------------------------------------------------------------

fn raw() -> RawBootConfig {
    RawBootConfig {
        verification_required: true,
        secure_mode_required: false,
        format_mask: 0b01,
        signature_mask: 0b01,
        digest_mask: 0b001,
        recovery: 0,
        min_security_version: 0,
    }
}

#[test]
fn missing_configuration_is_not_permissive() {
    let d = BootSecurityConfig::default();
    assert!(d.verification_required());
    assert!(d.secure_mode_required());
    assert_eq!(d.validate().unwrap_err(), E::InvalidBootConfig);
    assert_eq!(BootTrustSession::new(d).unwrap_err(), E::InvalidBootConfig);
    assert!(!d.accepts_format(ImageFormat::Elf64));
    assert!(!d.accepts_signature(SignatureAlgorithm::Ed25519));
    assert!(!d.accepts_digest(DigestAlgorithm::Sha256));
}

#[test]
fn invalid_and_contradictory_configurations_are_rejected() {
    assert!(BootSecurityConfig::from_raw(&raw()).is_ok());

    let mut r = raw();
    r.format_mask = 0;
    assert_eq!(
        BootSecurityConfig::from_raw(&r).unwrap_err(),
        E::InvalidBootConfig
    );
    let mut r = raw();
    r.digest_mask = 0;
    assert_eq!(
        BootSecurityConfig::from_raw(&r).unwrap_err(),
        E::InvalidBootConfig
    );
    // Verification required but no signature algorithm can ever satisfy it.
    let mut r = raw();
    r.signature_mask = 0;
    assert_eq!(
        BootSecurityConfig::from_raw(&r).unwrap_err(),
        E::InvalidBootConfig
    );
    // Unknown bits.
    for (f, s, d) in [
        (0b100u8, 0b01u8, 0b001u8),
        (0b01, 0b100, 0b001),
        (0b01, 0b01, 0b1000),
    ] {
        let mut r = raw();
        r.format_mask = f;
        r.signature_mask = s;
        r.digest_mask = d;
        assert_eq!(
            BootSecurityConfig::from_raw(&r).unwrap_err(),
            E::InvalidBootConfig
        );
    }
    // Unknown recovery id.
    let mut r = raw();
    r.recovery = 3;
    assert_eq!(
        BootSecurityConfig::from_raw(&r).unwrap_err(),
        E::InvalidBootConfig
    );
    // Measure-only contradictions: secure mode, signatures, recovery, version floor.
    let measure = RawBootConfig {
        verification_required: false,
        secure_mode_required: false,
        format_mask: 0b01,
        signature_mask: 0,
        digest_mask: 0b001,
        recovery: 0,
        min_security_version: 0,
    };
    assert!(BootSecurityConfig::from_raw(&measure).is_ok());
    for mutate in [
        (|r: &mut RawBootConfig| r.secure_mode_required = true) as fn(&mut RawBootConfig),
        |r| r.signature_mask = 0b01,
        |r| r.recovery = 1,
        |r| r.min_security_version = 1,
    ] {
        let mut r = measure;
        mutate(&mut r);
        assert_eq!(
            BootSecurityConfig::from_raw(&r).unwrap_err(),
            E::InvalidBootConfig
        );
    }
    // Secure mode forbids the restricted-boot recovery fallback.
    let mut r = raw();
    r.secure_mode_required = true;
    r.recovery = 2;
    assert_eq!(
        BootSecurityConfig::from_raw(&r).unwrap_err(),
        E::InvalidBootConfig
    );
    r.recovery = 1;
    assert!(BootSecurityConfig::from_raw(&r).is_ok());
}

#[test]
fn config_acceptance_sets_are_exact() {
    let c = BootSecurityConfig::verified(
        &[ImageFormat::Elf64],
        &[SignatureAlgorithm::Ed25519],
        &[DigestAlgorithm::Sha256],
        RecoveryPolicy::Disabled,
        true,
        0,
    )
    .unwrap();
    assert!(c.accepts_format(ImageFormat::Elf64));
    assert!(!c.accepts_format(ImageFormat::FlatBinary));
    assert!(c.accepts_signature(SignatureAlgorithm::Ed25519));
    assert!(!c.accepts_signature(SignatureAlgorithm::EcdsaP256Sha256));
    assert!(c.accepts_digest(DigestAlgorithm::Sha256));
    assert!(!c.accepts_digest(DigestAlgorithm::Sha512));
    // Empty slices produce an invalid config, not an "accept everything" one.
    assert_eq!(
        BootSecurityConfig::verified(
            &[],
            &[SignatureAlgorithm::Ed25519],
            &[DigestAlgorithm::Sha256],
            RecoveryPolicy::Disabled,
            false,
            0
        )
        .unwrap_err(),
        E::InvalidBootConfig
    );
}

// ---------------------------------------------------------------------------
// Image verification (fail-closed behaviour)
// ---------------------------------------------------------------------------

#[test]
fn complete_verification_succeeds_with_all_stages() {
    let w = world();
    let r = verify(&w, &w.desc, &w.bytes, &cfg(RecoveryPolicy::Disabled));
    assert_eq!(r.outcome(), VerificationOutcome::Verified);
    assert!(r.is_verified());
    assert_eq!(r.stages_completed(), ALL_STAGES);
    assert_eq!(r.signer(), Some(w.key.id()));
    assert_eq!(r.digest().unwrap().as_bytes(), &sha256(&w.bytes).unwrap());
}

#[test]
fn wrong_digest_is_rejected() {
    let w = world();
    let mut tampered = w.bytes.clone();
    tampered[100] ^= 1;
    let r = verify(&w, &w.desc, &tampered, &cfg(RecoveryPolicy::Disabled));
    assert_eq!(failure(&r), E::DigestMismatch);
    assert!(!r.is_verified());
    // The computed digest is still reported for measurement, and the digest stage did not complete.
    assert!(r.digest().is_some());
    assert_eq!(r.stages_completed() & STAGE_DIGEST, 0);
}

#[test]
fn wrong_expected_digest_with_valid_signature_is_rejected() {
    // Signature over a different digest than the image has.
    let w = world();
    let other = image_bytes(0x2000)
        .iter()
        .map(|b| b.wrapping_add(1))
        .collect::<Vec<u8>>();
    let desc = signed_desc(&other, &w.key, 3);
    let r = verify(&w, &desc, &w.bytes, &cfg(RecoveryPolicy::Disabled));
    assert_eq!(failure(&r), E::DigestMismatch);
}

#[test]
fn unknown_signing_key_is_rejected() {
    let w = world();
    let stranger = signing_key(0x91); // never enrolled
    let desc = signed_desc(&w.bytes, &stranger, 3);
    let r = verify(&w, &desc, &w.bytes, &cfg(RecoveryPolicy::Disabled));
    assert_eq!(failure(&r), E::UnknownKey);
    assert!(!r.is_verified());
}

#[test]
fn revoked_signing_key_is_rejected_by_verification() {
    let mut w = world();
    assert!(verify(&w, &w.desc, &w.bytes, &cfg(RecoveryPolicy::Disabled)).is_verified());
    w.keys.revoke(w.key.id()).unwrap();
    let r = verify(&w, &w.desc, &w.bytes, &cfg(RecoveryPolicy::Disabled));
    assert_eq!(failure(&r), E::RevokedKey);
}

#[test]
fn invalid_signature_is_rejected() {
    let w = world();
    let digest = BuiltinDigest
        .compute(DigestAlgorithm::Sha256, &w.bytes)
        .unwrap();
    let bogus = Signature::from_slice(SignatureAlgorithm::Ed25519, &[0x13; 64]).unwrap();
    let meta = VerificationMetadata::new()
        .with_digest(digest)
        .with_signature(bogus, *w.key.id())
        .with_security_version(3);
    let desc = ImageDescriptor::new(params(w.bytes.len() as u64), meta).unwrap();
    let r = verify(&w, &desc, &w.bytes, &cfg(RecoveryPolicy::Disabled));
    assert_eq!(failure(&r), E::InvalidSignature);
}

#[test]
fn modified_image_metadata_invalidates_the_signature() {
    let w = world();
    let digest = BuiltinDigest
        .compute(DigestAlgorithm::Sha256, &w.bytes)
        .unwrap();
    let genuine = *w.desc.metadata().signature().unwrap();
    let rebuild = |p: ImageParams, sv: u32| {
        let meta = VerificationMetadata::new()
            .with_digest(digest)
            .with_signature(genuine, *w.key.id())
            .with_security_version(sv);
        ImageDescriptor::new(p, meta).unwrap()
    };
    let c = cfg(RecoveryPolicy::Disabled);
    // Untouched metadata verifies (sanity).
    assert!(verify(&w, &rebuild(params(0x2000), 3), &w.bytes, &c).is_verified());
    // Altered security version.
    assert_eq!(
        failure(&verify(&w, &rebuild(params(0x2000), 4), &w.bytes, &c)),
        E::InvalidSignature
    );
    // Altered identity.
    let mut p = params(0x2000);
    p.identity = ImageIdentity::new([0x43; 32]);
    assert_eq!(
        failure(&verify(&w, &rebuild(p, 3), &w.bytes, &c)),
        E::InvalidSignature
    );
    // Altered format.
    let mut p = params(0x2000);
    p.format = ImageFormat::FlatBinary;
    assert_eq!(
        failure(&verify(&w, &rebuild(p, 3), &w.bytes, &c)),
        E::InvalidSignature
    );
}

#[test]
fn missing_evidence_fails_when_verification_is_required() {
    let w = world();
    let c = cfg(RecoveryPolicy::Disabled);
    let digest = BuiltinDigest
        .compute(DigestAlgorithm::Sha256, &w.bytes)
        .unwrap();
    let genuine = *w.desc.metadata().signature().unwrap();
    let size = w.bytes.len() as u64;
    let none = ImageDescriptor::new(params(size), VerificationMetadata::new()).unwrap();
    assert_eq!(
        failure(&verify(&w, &none, &w.bytes, &c)),
        E::MissingEvidence
    );
    let no_sig = ImageDescriptor::new(
        params(size),
        VerificationMetadata::new().with_digest(digest),
    )
    .unwrap();
    assert_eq!(
        failure(&verify(&w, &no_sig, &w.bytes, &c)),
        E::MissingEvidence
    );
    let no_digest = ImageDescriptor::new(
        params(size),
        VerificationMetadata::new().with_signature(genuine, *w.key.id()),
    )
    .unwrap();
    assert_eq!(
        failure(&verify(&w, &no_digest, &w.bytes, &c)),
        E::MissingEvidence
    );
}

#[test]
fn unsupported_format_is_rejected() {
    let w = world();
    let only_flat = BootSecurityConfig::verified(
        &[ImageFormat::FlatBinary],
        &[SignatureAlgorithm::Ed25519],
        &[DigestAlgorithm::Sha256],
        RecoveryPolicy::Disabled,
        false,
        0,
    )
    .unwrap();
    assert_eq!(
        failure(&verify(&w, &w.desc, &w.bytes, &only_flat)),
        E::UnsupportedFormat
    );
}

#[test]
fn signature_and_digest_downgrades_are_rejected() {
    let w = world();
    // Config accepts only Ed25519/SHA-256; an image offering anything else is refused.
    let digest = BuiltinDigest
        .compute(DigestAlgorithm::Sha256, &w.bytes)
        .unwrap();
    let p256_sig = Signature::from_slice(SignatureAlgorithm::EcdsaP256Sha256, &[9; 64]).unwrap();
    let meta = VerificationMetadata::new()
        .with_digest(digest)
        .with_signature(p256_sig, *w.key.id())
        .with_security_version(3);
    let desc = ImageDescriptor::new(params(w.bytes.len() as u64), meta).unwrap();
    assert_eq!(
        failure(&verify(&w, &desc, &w.bytes, &cfg(RecoveryPolicy::Disabled))),
        E::UnsupportedAlgorithm
    );

    let sha384 = Digest::from_slice(DigestAlgorithm::Sha384, &[1; 48]).unwrap();
    let meta = VerificationMetadata::new()
        .with_digest(sha384)
        .with_signature(*w.desc.metadata().signature().unwrap(), *w.key.id())
        .with_security_version(3);
    let desc = ImageDescriptor::new(params(w.bytes.len() as u64), meta).unwrap();
    assert_eq!(
        failure(&verify(&w, &desc, &w.bytes, &cfg(RecoveryPolicy::Disabled))),
        E::UnsupportedAlgorithm
    );

    // An accepted-but-unimplemented digest still fails closed (no weaker substitute).
    let wide_cfg = BootSecurityConfig::verified(
        &[ImageFormat::Elf64],
        &[SignatureAlgorithm::Ed25519],
        &[DigestAlgorithm::Sha256, DigestAlgorithm::Sha384],
        RecoveryPolicy::Disabled,
        false,
        0,
    )
    .unwrap();
    assert_eq!(
        failure(&verify(&w, &desc, &w.bytes, &wide_cfg)),
        E::UnsupportedAlgorithm
    );
}

#[test]
fn rollback_below_minimum_security_version_is_rejected() {
    let w = world();
    let floor = BootSecurityConfig::verified(
        &[ImageFormat::Elf64],
        &[SignatureAlgorithm::Ed25519],
        &[DigestAlgorithm::Sha256],
        RecoveryPolicy::Disabled,
        false,
        5,
    )
    .unwrap();
    assert_eq!(
        failure(&verify(&w, &w.desc, &w.bytes, &floor)),
        E::VersionTooOld
    );
    let newer = signed_desc(&w.bytes, &w.key, 5);
    assert!(verify(&w, &newer, &w.bytes, &floor).is_verified());
}

#[test]
fn production_verifier_never_verifies_anything() {
    let w = world();
    let r = verify_image(
        &w.desc,
        &w.bytes,
        &cfg(RecoveryPolicy::Disabled),
        &w.keys,
        &BuiltinDigest,
        &FailClosedVerifier,
    );
    assert_eq!(failure(&r), E::UnsupportedAlgorithm);
    assert!(!r.is_verified());
    // Digest passed, signature did not: a partial verification is reported as failure.
    assert_ne!(r.stages_completed() & STAGE_DIGEST, 0);
    assert_ne!(r.stages_completed(), ALL_STAGES);
    // With an empty key store the lookup fails before the verifier is consulted.
    let empty = KeyStore::new(ANCHOR_ID);
    let r = verify_image(
        &w.desc,
        &w.bytes,
        &cfg(RecoveryPolicy::Disabled),
        &empty,
        &BuiltinDigest,
        &FailClosedVerifier,
    );
    assert_eq!(failure(&r), E::UnknownKey);
}

#[test]
fn invalid_configuration_fails_verification() {
    let w = world();
    let r = verify(&w, &w.desc, &w.bytes, &BootSecurityConfig::default());
    assert_eq!(failure(&r), E::InvalidBootConfig);
    assert_eq!(r.stages_completed(), 0);
}

#[test]
fn measure_only_never_reports_verified() {
    let w = world();
    let c = BootSecurityConfig::measure_only(&[ImageFormat::Elf64], &[DigestAlgorithm::Sha256])
        .unwrap();
    let bare =
        ImageDescriptor::new(params(w.bytes.len() as u64), VerificationMetadata::new()).unwrap();
    let r = verify(&w, &bare, &w.bytes, &c);
    assert_eq!(r.outcome(), VerificationOutcome::NotVerified);
    assert!(!r.is_verified());
    assert_eq!(r.digest().unwrap().as_bytes(), &sha256(&w.bytes).unwrap());
    // Even a fully signed image is not "Verified" in measure-only mode.
    assert_eq!(
        verify(&w, &w.desc, &w.bytes, &c).outcome(),
        VerificationOutcome::NotVerified
    );
    // No implemented accepted digest: fail closed.
    let c384 = BootSecurityConfig::measure_only(&[ImageFormat::Elf64], &[DigestAlgorithm::Sha384])
        .unwrap();
    assert_eq!(
        failure(&verify(&w, &bare, &w.bytes, &c384)),
        E::UnsupportedAlgorithm
    );
}

#[test]
fn integrity_digest_helpers_detect_changes() {
    let b = image_bytes(300);
    let d = BuiltinDigest.compute(DigestAlgorithm::Sha256, &b).unwrap();
    assert!(integrity::verify_digest(&b, &d, &BuiltinDigest).is_ok());
    let mut changed = b.clone();
    changed[299] ^= 0x80;
    assert_eq!(
        integrity::verify_digest(&changed, &d, &BuiltinDigest).unwrap_err(),
        E::DigestMismatch
    );
    let c = cfg(RecoveryPolicy::Disabled);
    assert_eq!(integrity::check_expected_digest(&d, &c), Ok(()));
    let sha512 = Digest::from_slice(DigestAlgorithm::Sha512, &[0; 64]).unwrap();
    assert_eq!(
        integrity::check_expected_digest(&sha512, &c).unwrap_err(),
        E::UnsupportedAlgorithm
    );
}

// ---------------------------------------------------------------------------
// Trust state machine
// ---------------------------------------------------------------------------

#[test]
fn transition_table_is_exactly_the_documented_set() {
    use TrustState::*;
    let allowed = [
        (Uninitialized, PendingVerification),
        (PendingVerification, Verified),
        (PendingVerification, Rejected),
        (PendingVerification, Restricted),
        (Rejected, RecoveryRequired),
        (RecoveryRequired, Restricted),
    ];
    for from in TrustState::ALL {
        for to in TrustState::ALL {
            assert_eq!(
                is_valid_transition(from, to),
                allowed.contains(&(from, to)),
                "{from:?} -> {to:?}"
            );
        }
    }
}

#[test]
fn trust_machine_follows_valid_paths_only() {
    let w = world();
    let good = verify(&w, &w.desc, &w.bytes, &cfg(RecoveryPolicy::Disabled));
    let mut m = TrustMachine::new();
    assert_eq!(m.state(), TrustState::Uninitialized);
    // Cannot skip pending.
    assert_eq!(
        m.mark_verified(&good).unwrap_err(),
        E::InvalidTrustTransition
    );
    assert_eq!(
        m.reject(E::VerificationFailed).unwrap_err(),
        E::InvalidTrustTransition
    );
    assert_eq!(m.require_recovery().unwrap_err(), E::InvalidTrustTransition);
    assert_eq!(
        m.accept_restricted_recovery().unwrap_err(),
        E::InvalidTrustTransition
    );
    m.begin_verification().unwrap();
    assert_eq!(
        m.begin_verification().unwrap_err(),
        E::InvalidTrustTransition
    );
    m.mark_verified(&good).unwrap();
    assert!(m.is_verified());
    // Verified is terminal.
    assert_eq!(
        m.reject(E::VerificationFailed).unwrap_err(),
        E::InvalidTrustTransition
    );
    assert_eq!(
        m.begin_verification().unwrap_err(),
        E::InvalidTrustTransition
    );
    assert_eq!(m.state(), TrustState::Verified);
}

#[test]
fn missing_evidence_cannot_establish_trust() {
    let w = world();
    let mut bad_bytes = w.bytes.clone();
    bad_bytes[0] ^= 1;
    let failed = verify(&w, &w.desc, &bad_bytes, &cfg(RecoveryPolicy::Disabled));
    let mut m = TrustMachine::new();
    m.begin_verification().unwrap();
    assert_eq!(m.mark_verified(&failed).unwrap_err(), E::MissingEvidence);
    assert_eq!(m.state(), TrustState::PendingVerification);
    // A NotVerified (measure-only) report cannot establish Verified either.
    let c = BootSecurityConfig::measure_only(&[ImageFormat::Elf64], &[DigestAlgorithm::Sha256])
        .unwrap();
    let measured = verify(&w, &w.desc, &w.bytes, &c);
    assert_eq!(m.mark_verified(&measured).unwrap_err(), E::MissingEvidence);
    assert_eq!(m.state(), TrustState::PendingVerification);
    // And a failed report cannot be used for the restricted-unverified path.
    assert_eq!(
        m.mark_restricted_unverified(&failed).unwrap_err(),
        E::MissingEvidence
    );
}

#[test]
fn rejected_image_cannot_become_verified() {
    let w = world();
    let good = verify(&w, &w.desc, &w.bytes, &cfg(RecoveryPolicy::Disabled));
    let mut m = TrustMachine::new();
    m.begin_verification().unwrap();
    m.reject(E::DigestMismatch).unwrap();
    assert_eq!(m.rejection(), Some(E::DigestMismatch));
    // Even a genuinely verified report cannot revive a rejected boot.
    assert_eq!(
        m.mark_verified(&good).unwrap_err(),
        E::InvalidTrustTransition
    );
    assert_eq!(m.state(), TrustState::Rejected);
    assert_eq!(
        m.begin_verification().unwrap_err(),
        E::InvalidTrustTransition
    );
    m.require_recovery().unwrap();
    assert_eq!(
        m.mark_verified(&good).unwrap_err(),
        E::InvalidTrustTransition
    );
    assert_eq!(m.state(), TrustState::RecoveryRequired);
    m.accept_restricted_recovery().unwrap();
    assert_eq!(m.state(), TrustState::Restricted);
    assert!(!m.is_verified());
    assert_eq!(
        m.mark_verified(&good).unwrap_err(),
        E::InvalidTrustTransition
    );
}

#[test]
fn transitions_are_deterministic() {
    let w = world();
    let good = verify(&w, &w.desc, &w.bytes, &cfg(RecoveryPolicy::Disabled));
    let run = || {
        let mut m = TrustMachine::new();
        m.begin_verification().unwrap();
        m.mark_verified(&good).unwrap();
        m.state()
    };
    assert_eq!(run(), run());
}

// ---------------------------------------------------------------------------
// Measurement log
// ---------------------------------------------------------------------------

fn result_event(r: MeasuredResult) -> MeasurementEvent {
    MeasurementEvent::VerificationResult {
        identity: ImageIdentity::new([1; 32]),
        anchor: ANCHOR_ID,
        result: r,
    }
}

#[test]
fn measurement_log_records_and_chains() {
    let mut log = MeasurementLog::new();
    assert!(log.is_empty());
    assert_eq!(log.chain_head(), &[0u8; 32]);
    assert!(log.verify_chain());
    let digest = BuiltinDigest
        .compute(DigestAlgorithm::Sha256, b"img")
        .unwrap();
    assert_eq!(
        log.record(MeasurementEvent::ImageMeasured {
            identity: ImageIdentity::new([1; 32]),
            digest
        })
        .unwrap(),
        0
    );
    assert_eq!(
        log.record(result_event(MeasuredResult::Failed(E::DigestMismatch)))
            .unwrap(),
        1
    );
    assert_eq!(
        log.record(MeasurementEvent::StateTransition {
            from: TrustState::PendingVerification,
            to: TrustState::Rejected
        })
        .unwrap(),
        2
    );
    assert_eq!(log.len(), 3);
    assert_eq!(log.iter().count(), 3);
    assert!(log.verify_chain());
    assert_ne!(log.chain_head(), &[0u8; 32]);
    // Records are readable but only through shared references.
    let first = log.iter().next().unwrap();
    assert_eq!(first.seq(), 0);
    match first.event() {
        MeasurementEvent::ImageMeasured { digest: d, .. } => {
            assert_eq!(d.as_bytes(), digest.as_bytes())
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn measurement_chain_depends_on_content_and_order() {
    let mut a = MeasurementLog::new();
    let mut b = MeasurementLog::new();
    a.record(result_event(MeasuredResult::Verified)).unwrap();
    b.record(result_event(MeasuredResult::NotVerified)).unwrap();
    assert_ne!(a.chain_head(), b.chain_head());
    let mut c = MeasurementLog::new();
    let mut d = MeasurementLog::new();
    c.record(result_event(MeasuredResult::Verified)).unwrap();
    c.record(result_event(MeasuredResult::NotVerified)).unwrap();
    d.record(result_event(MeasuredResult::NotVerified)).unwrap();
    d.record(result_event(MeasuredResult::Verified)).unwrap();
    assert_ne!(c.chain_head(), d.chain_head());
    // Different failure codes are distinguished.
    let mut e1 = MeasurementLog::new();
    let mut e2 = MeasurementLog::new();
    e1.record(result_event(MeasuredResult::Failed(E::UnknownKey)))
        .unwrap();
    e2.record(result_event(MeasuredResult::Failed(E::RevokedKey)))
        .unwrap();
    assert_ne!(e1.chain_head(), e2.chain_head());
}

#[test]
fn measurement_buffer_exhaustion_is_safe() {
    let mut log = MeasurementLog::new();
    assert_eq!(log.capacity(), MAX_MEASUREMENTS);
    for i in 0..MAX_MEASUREMENTS {
        assert_eq!(
            log.record(result_event(MeasuredResult::Verified)).unwrap(),
            i as u32
        );
    }
    assert_eq!(log.remaining(), 0);
    let head = *log.chain_head();
    assert_eq!(
        log.record(result_event(MeasuredResult::Verified))
            .unwrap_err(),
        E::CapacityExhausted
    );
    // Nothing was overwritten or advanced.
    assert_eq!(log.len(), MAX_MEASUREMENTS);
    assert_eq!(log.chain_head(), &head);
    assert!(log.verify_chain());
}

#[test]
fn corrupted_measurement_chain_is_detected() {
    let mut log = MeasurementLog::new();
    for _ in 0..4 {
        log.record(result_event(MeasuredResult::Verified)).unwrap();
    }
    assert!(log.verify_chain());
    log.corrupt_for_test(1);
    assert!(!log.verify_chain());
}

// ---------------------------------------------------------------------------
// Boot handoff
// ---------------------------------------------------------------------------

fn boot_info(count: usize) -> BootInfo {
    BootInfo {
        magic: MAGIC,
        version: VERSION,
        total_size: (SIZE + count * MEM_REGION_SIZE) as u32,
        arch: ARCH_X86_64,
        flags: 0,
        memmap_paddr: 0x8000,
        memmap_count: count as u64,
        kernel_phys_start: 0x10_0000,
        kernel_phys_end: 0x20_0000,
        kernel_entry: 0x10_0020,
        framebuffer_paddr: 0,
        framebuffer_size: 0,
        rsdp_paddr: 0,
    }
}

fn region(start: u64, size: u64, kind: u32) -> MemRegion {
    MemRegion {
        start,
        size,
        kind,
        _pad: 0,
    }
}

fn handoff_image() -> ImageDescriptor {
    ImageDescriptor::new(params(0x2000), VerificationMetadata::new()).unwrap()
}

fn handoff(info: &BootInfo, regions: &[MemRegion]) -> Result<()> {
    let mut scratch = [Interval::EMPTY; MAX_OUT];
    validate_bootinfo_handoff(info, regions, &mut scratch, &handoff_image())
}

#[test]
fn valid_bootinfo_handoff_is_accepted() {
    let regions = [region(0x1000, 0x9000, 1)];
    assert_eq!(handoff(&boot_info(1), &regions), Ok(()));
    // Optional objects outside the kernel are fine.
    let mut info = boot_info(1);
    info.flags = FLAG_FRAMEBUFFER | FLAG_ACPI_RSDP;
    info.framebuffer_paddr = 0x8000_0000;
    info.framebuffer_size = 0x1000;
    info.rsdp_paddr = 0x10000;
    assert_eq!(handoff(&info, &regions), Ok(()));
}

#[test]
fn malformed_bootinfo_handoffs_are_rejected_by_reused_validation() {
    let regions = [region(0x1000, 0x9000, 1)];
    let mut info = boot_info(1);
    info.version = 99;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
    let mut info = boot_info(1);
    info.magic = 0;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
    let mut info = boot_info(1);
    info.kernel_phys_start = 0x10_0004;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
    // Region count disagrees with the header.
    let mut info = boot_info(1);
    info.memmap_count = 2;
    info.total_size = (SIZE + 2 * MEM_REGION_SIZE) as u32;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
    // Reserved-only map has no usable memory.
    assert_eq!(
        handoff(&boot_info(1), &[region(0x1000, 0x1000, 2)]).unwrap_err(),
        E::InvalidHandoff
    );
    // Overflowing region.
    assert_eq!(
        handoff(&boot_info(1), &[region(u64::MAX, 2, 1)]).unwrap_err(),
        E::AddressOverflow
    );
    // Overflowing count.
    let mut info = boot_info(1);
    info.memmap_count = u64::MAX;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::AddressOverflow);
}

#[test]
fn handoff_inconsistent_with_image_is_rejected() {
    let regions = [region(0x1000, 0x9000, 1)];
    // Image not inside the reported kernel range.
    let mut info = boot_info(1);
    info.kernel_phys_start = 0x10_1000;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
    let mut info = boot_info(1);
    info.kernel_phys_end = 0x10_1000; // image is 0x2000 long
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
    // Entry differs from the descriptor.
    let mut info = boot_info(1);
    info.kernel_entry = 0x10_0040;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
    // Entry outside the image altogether.
    let mut info = boot_info(1);
    info.kernel_entry = 0x30_0000;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
}

#[test]
fn handoff_objects_overlapping_the_kernel_are_rejected() {
    let regions = [region(0x1000, 0x9000, 1)];
    let mut info = boot_info(1);
    info.memmap_paddr = 0x10_0000;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
    let mut info = boot_info(1);
    info.flags = FLAG_FRAMEBUFFER;
    info.framebuffer_paddr = 0x10_0000;
    info.framebuffer_size = 0x1000;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
    let mut info = boot_info(1);
    info.flags = FLAG_ACPI_RSDP;
    info.rsdp_paddr = 0x10_0100;
    assert_eq!(handoff(&info, &regions).unwrap_err(), E::InvalidHandoff);
}

#[test]
fn multiboot_handoff_is_validated_without_bootinfo() {
    let img = handoff_image();
    let ok = MultibootHandoff {
        kernel_start: 0x10_0000,
        kernel_end: 0x20_0000,
        entry: 0x10_0020,
    };
    assert_eq!(validate_multiboot_handoff(&ok, &img), Ok(()));
    let bad = [
        MultibootHandoff {
            kernel_start: 0x20_0000,
            kernel_end: 0x10_0000,
            ..ok
        }, // inverted
        MultibootHandoff {
            kernel_start: 0x10_0000,
            kernel_end: 0x10_0000,
            ..ok
        }, // empty
        MultibootHandoff {
            kernel_start: 0x10_0004,
            ..ok
        }, // misaligned
        MultibootHandoff {
            kernel_end: 0x20_0004,
            ..ok
        }, // misaligned
        MultibootHandoff {
            kernel_start: 0x10_1000,
            ..ok
        }, // image outside
        MultibootHandoff {
            kernel_end: 0x10_1000,
            ..ok
        }, // image outside
        MultibootHandoff {
            entry: 0x10_0040,
            ..ok
        }, // entry mismatch
        MultibootHandoff { entry: 0, ..ok },
    ];
    for (i, h) in bad.iter().enumerate() {
        assert_eq!(
            validate_multiboot_handoff(h, &img).unwrap_err(),
            E::InvalidHandoff,
            "case {i}"
        );
    }
}

// ---------------------------------------------------------------------------
// Policy and session (recovery behaviour)
// ---------------------------------------------------------------------------

#[test]
fn policy_decisions_are_deterministic_and_never_implicitly_allow() {
    let strict = BootPolicy::from_config(&cfg(RecoveryPolicy::Disabled));
    assert_eq!(strict.mode(), EnforcementMode::Strict);
    assert_eq!(
        strict.decide(VerificationOutcome::Verified),
        Directive::Accept
    );
    // NotVerified is not acceptable in strict mode.
    assert_eq!(
        strict.decide(VerificationOutcome::NotVerified),
        Directive::Reject {
            reason: E::VerificationFailed
        }
    );
    for e in [
        E::UnsupportedAlgorithm,
        E::UnknownKey,
        E::RevokedKey,
        E::MissingEvidence,
        E::DigestMismatch,
    ] {
        assert_eq!(
            strict.decide(VerificationOutcome::Failed(e)),
            Directive::Reject { reason: e }
        );
        assert_eq!(
            strict.decide(VerificationOutcome::Failed(e)),
            strict.decide(VerificationOutcome::Failed(e))
        );
    }
    let measure = BootPolicy::from_config(
        &BootSecurityConfig::measure_only(&[ImageFormat::Elf64], &[DigestAlgorithm::Sha256])
            .unwrap(),
    );
    assert_eq!(measure.mode(), EnforcementMode::MeasureOnly);
    assert_eq!(
        measure.decide(VerificationOutcome::NotVerified),
        Directive::AcceptRestricted
    );
    // "Verified" cannot occur in measure-only mode; if it does, reject.
    assert_eq!(
        measure.decide(VerificationOutcome::Verified),
        Directive::Reject {
            reason: E::VerificationFailed
        }
    );
}

fn run_session(c: BootSecurityConfig, w: &World, bytes: &[u8]) -> (BootTrustSession, BootDecision) {
    let mut s = BootTrustSession::new(c).unwrap();
    let d = s.evaluate(&w.desc, bytes, &w.keys, &BuiltinDigest, &MockVerifier);
    (s, d)
}

#[test]
fn session_verified_boot_is_logged_and_chained() {
    let w = world();
    let (s, d) = run_session(cfg(RecoveryPolicy::Disabled), &w, &w.bytes);
    assert_eq!(d, BootDecision::Proceed);
    assert_eq!(s.state(), TrustState::Verified);
    assert!(s.machine().is_verified());
    assert!(s.log().verify_chain());
    // transition, image measured, result, transition
    assert_eq!(s.log().len(), 4);
    let kinds: Vec<_> = s.log().iter().map(|r| *r.event()).collect();
    assert!(matches!(
        kinds[0],
        MeasurementEvent::StateTransition {
            to: TrustState::PendingVerification,
            ..
        }
    ));
    assert!(matches!(kinds[1], MeasurementEvent::ImageMeasured { .. }));
    match kinds[2] {
        MeasurementEvent::VerificationResult { result, anchor, .. } => {
            assert_eq!(result, MeasuredResult::Verified);
            assert_eq!(anchor, ANCHOR_ID);
        }
        _ => panic!("expected result event"),
    }
    assert!(matches!(
        kinds[3],
        MeasurementEvent::StateTransition {
            to: TrustState::Verified,
            ..
        }
    ));
}

#[test]
fn session_failure_without_recovery_halts_and_never_verifies() {
    let w = world();
    let mut bad = w.bytes.clone();
    bad[7] ^= 0xFF;
    let (s, d) = run_session(cfg(RecoveryPolicy::Disabled), &w, &bad);
    assert_eq!(d, BootDecision::Halt(E::DigestMismatch));
    assert_eq!(s.state(), TrustState::Rejected);
    assert!(!s.machine().is_verified());
    assert_eq!(s.machine().rejection(), Some(E::DigestMismatch));
    assert!(s.log().verify_chain());
    // The failed digest was still measured, and the failure recorded.
    assert!(s.log().iter().any(|r| matches!(
        r.event(),
        MeasurementEvent::VerificationResult {
            result: MeasuredResult::Failed(E::DigestMismatch),
            ..
        }
    )));
}

#[test]
fn session_with_recovery_requires_the_operator() {
    let w = world();
    let mut bad = w.bytes.clone();
    bad[0] ^= 1;
    let (mut s, d) = run_session(cfg(RecoveryPolicy::OperatorRequired), &w, &bad);
    assert_eq!(d, BootDecision::RecoveryRequired(E::DigestMismatch));
    assert_eq!(s.state(), TrustState::RecoveryRequired);
    // Restricted boot was not configured: choosing it is refused and changes nothing.
    assert_eq!(s.choose_restricted_recovery().unwrap_err(), E::Unauthorized);
    assert_eq!(s.state(), TrustState::RecoveryRequired);
    // The session cannot be re-evaluated into a verified state.
    let again = s.evaluate(&w.desc, &w.bytes, &w.keys, &BuiltinDigest, &MockVerifier);
    assert_eq!(again, BootDecision::Halt(E::InvalidTrustTransition));
    assert_eq!(s.state(), TrustState::RecoveryRequired);
    assert!(s.log().verify_chain());
}

#[test]
fn restricted_recovery_is_explicit_and_grants_no_trust() {
    let w = world();
    let mut bad = w.bytes.clone();
    bad[1] ^= 1;
    let (mut s, d) = run_session(cfg(RecoveryPolicy::AllowRestricted), &w, &bad);
    assert_eq!(d, BootDecision::RecoveryRequired(E::DigestMismatch));
    // Nothing happened automatically.
    assert_eq!(s.state(), TrustState::RecoveryRequired);
    s.choose_restricted_recovery().unwrap();
    assert_eq!(s.state(), TrustState::Restricted);
    assert!(!s.machine().is_verified());
    // It is recorded.
    assert!(s.log().iter().any(|r| matches!(
        r.event(),
        MeasurementEvent::StateTransition {
            from: TrustState::RecoveryRequired,
            to: TrustState::Restricted
        }
    )));
    assert!(s.log().verify_chain());
    // Cannot be chosen twice.
    assert_eq!(
        s.choose_restricted_recovery().unwrap_err(),
        E::InvalidTrustTransition
    );
}

#[test]
fn restricted_recovery_is_refused_outside_recovery_state() {
    let w = world();
    let (mut ok, _) = run_session(cfg(RecoveryPolicy::AllowRestricted), &w, &w.bytes);
    assert_eq!(ok.state(), TrustState::Verified);
    assert_eq!(
        ok.choose_restricted_recovery().unwrap_err(),
        E::InvalidTrustTransition
    );
    assert_eq!(ok.state(), TrustState::Verified);
    let mut fresh = BootTrustSession::new(cfg(RecoveryPolicy::AllowRestricted)).unwrap();
    assert_eq!(
        fresh.choose_restricted_recovery().unwrap_err(),
        E::InvalidTrustTransition
    );
    assert_eq!(fresh.state(), TrustState::Uninitialized);
}

#[test]
fn session_with_production_verifier_is_fail_closed() {
    let w = world();
    let mut s = BootTrustSession::new(cfg(RecoveryPolicy::OperatorRequired)).unwrap();
    let d = s.evaluate(
        &w.desc,
        &w.bytes,
        &w.keys,
        &BuiltinDigest,
        &FailClosedVerifier,
    );
    assert_eq!(d, BootDecision::RecoveryRequired(E::UnsupportedAlgorithm));
    assert!(!s.machine().is_verified());
    assert_ne!(s.state(), TrustState::Verified);
    let mut s2 = BootTrustSession::new(cfg(RecoveryPolicy::Disabled)).unwrap();
    let d2 = s2.evaluate(
        &w.desc,
        &w.bytes,
        &w.keys,
        &BuiltinDigest,
        &FailClosedVerifier,
    );
    assert_eq!(d2, BootDecision::Halt(E::UnsupportedAlgorithm));
    assert_eq!(s2.state(), TrustState::Rejected);
}

#[test]
fn session_measure_only_proceeds_restricted_never_verified() {
    let w = world();
    let c = BootSecurityConfig::measure_only(&[ImageFormat::Elf64], &[DigestAlgorithm::Sha256])
        .unwrap();
    let (s, d) = run_session(c, &w, &w.bytes);
    assert_eq!(d, BootDecision::ProceedRestricted);
    assert_eq!(s.state(), TrustState::Restricted);
    assert!(!s.machine().is_verified());
    assert!(s.log().verify_chain());
}

#[test]
fn session_missing_evidence_and_unknown_key_halt() {
    let w = world();
    let bare =
        ImageDescriptor::new(params(w.bytes.len() as u64), VerificationMetadata::new()).unwrap();
    let mut s = BootTrustSession::new(cfg(RecoveryPolicy::Disabled)).unwrap();
    assert_eq!(
        s.evaluate(&bare, &w.bytes, &w.keys, &BuiltinDigest, &MockVerifier),
        BootDecision::Halt(E::MissingEvidence)
    );
    let stranger = signing_key(0x92);
    let desc = signed_desc(&w.bytes, &stranger, 3);
    let mut s = BootTrustSession::new(cfg(RecoveryPolicy::Disabled)).unwrap();
    assert_eq!(
        s.evaluate(&desc, &w.bytes, &w.keys, &BuiltinDigest, &MockVerifier),
        BootDecision::Halt(E::UnknownKey)
    );
    assert_eq!(s.state(), TrustState::Rejected);
}

#[test]
fn session_refuses_to_start_when_the_log_cannot_hold_an_evaluation() {
    let w = world();
    // Exactly enough room: a verified boot succeeds.
    let mut s = BootTrustSession::new(cfg(RecoveryPolicy::Disabled)).unwrap();
    s.fill_log_for_test(MAX_MEASUREMENTS - RECORDS_PER_EVALUATION);
    assert_eq!(
        s.evaluate(&w.desc, &w.bytes, &w.keys, &BuiltinDigest, &MockVerifier),
        BootDecision::Proceed
    );
    assert!(s.log().verify_chain());
    // One slot short: never trusted, never partially logged.
    let mut s = BootTrustSession::new(cfg(RecoveryPolicy::Disabled)).unwrap();
    s.fill_log_for_test(MAX_MEASUREMENTS - RECORDS_PER_EVALUATION + 1);
    let before = s.log().len();
    assert_eq!(
        s.evaluate(&w.desc, &w.bytes, &w.keys, &BuiltinDigest, &MockVerifier),
        BootDecision::Halt(E::CapacityExhausted)
    );
    assert_eq!(s.state(), TrustState::Uninitialized);
    assert_eq!(s.log().len(), before);
}

#[test]
fn restricted_recovery_needs_log_space() {
    let w = world();
    let mut bad = w.bytes.clone();
    bad[2] ^= 1;
    let mut s = BootTrustSession::new(cfg(RecoveryPolicy::AllowRestricted)).unwrap();
    s.fill_log_for_test(MAX_MEASUREMENTS - RECORDS_PER_EVALUATION);
    assert_eq!(
        s.evaluate(&w.desc, &bad, &w.keys, &BuiltinDigest, &MockVerifier),
        BootDecision::RecoveryRequired(E::DigestMismatch)
    );
    // The failing path uses 5 records, so the log is full: choosing is refused, state unchanged.
    assert_eq!(s.log().remaining(), 0);
    assert_eq!(
        s.choose_restricted_recovery().unwrap_err(),
        E::CapacityExhausted
    );
    assert_eq!(s.state(), TrustState::RecoveryRequired);
}

// ---------------------------------------------------------------------------
// Errors and production-path guards
// ---------------------------------------------------------------------------

#[test]
fn error_codes_are_unique_and_messages_non_empty() {
    let all = [
        E::InvalidImage,
        E::InvalidImageRange,
        E::AddressOverflow,
        E::InvalidEntryPoint,
        E::UnsupportedFormat,
        E::UnsupportedAlgorithm,
        E::InvalidDigest,
        E::DigestMismatch,
        E::InvalidSignature,
        E::UnknownKey,
        E::RevokedKey,
        E::UntrustedKey,
        E::MissingEvidence,
        E::VerificationFailed,
        E::InvalidTrustTransition,
        E::InvalidBootConfig,
        E::InvalidHandoff,
        E::CapacityExhausted,
        E::DuplicateKey,
        E::DuplicateTrustAnchor,
        E::InvalidKey,
        E::InvalidTrustAnchor,
        E::Unauthorized,
        E::VersionTooOld,
    ];
    for (i, a) in all.iter().enumerate() {
        assert!(!a.as_str().is_empty());
        assert_eq!(std::format!("{a}"), a.as_str());
        for b in &all[i + 1..] {
            assert_ne!(a.code(), b.code(), "{a:?} vs {b:?}");
        }
    }
}

const PRODUCTION_SOURCES: [(&str, &str); 15] = [
    ("boot_config.rs", include_str!("boot_config.rs")),
    ("boot_measurement.rs", include_str!("boot_measurement.rs")),
    ("digest.rs", include_str!("digest.rs")),
    ("error.rs", include_str!("error.rs")),
    ("handoff.rs", include_str!("handoff.rs")),
    ("image.rs", include_str!("image.rs")),
    ("image_verify.rs", include_str!("image_verify.rs")),
    ("integrity.rs", include_str!("integrity.rs")),
    ("key_store.rs", include_str!("key_store.rs")),
    ("policy.rs", include_str!("policy.rs")),
    ("public_key.rs", include_str!("public_key.rs")),
    ("signature.rs", include_str!("signature.rs")),
    ("trust.rs", include_str!("trust.rs")),
    ("trust_anchor.rs", include_str!("trust_anchor.rs")),
    ("validation.rs", include_str!("validation.rs")),
];

#[test]
fn no_test_verifier_exists_in_production_sources() {
    let mut impls = 0;
    for (name, src) in PRODUCTION_SOURCES {
        assert!(
            !src.contains("MockVerifier"),
            "{name} references the test double"
        );
        impls += src.matches("impl SignatureVerifier for").count();
    }
    // The only production verifier is the fail-closed one.
    assert_eq!(impls, 1);
    assert!(include_str!("signature.rs").contains("impl SignatureVerifier for FailClosedVerifier"));
}

#[test]
fn production_sources_contain_no_private_key_material_or_unsafe() {
    for (name, src) in PRODUCTION_SOURCES {
        // Count only code that would actually compile in: look for the keyword
        // forms, not prose in comments.
        for line in src.lines() {
            let code = line.split("//").next().unwrap_or("");
            assert!(!code.contains("unsafe"), "{name}: unsafe code: {line}");
            assert!(!code.contains("PRIVATE KEY"), "{name}: {line}");
        }
    }
}
