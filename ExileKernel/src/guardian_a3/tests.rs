//! Host tests for the A3 authorization bridge.
//! These tests never manufacture trust-anchor credentials or claim to test cryptography.
use super::authorization::{AuthorizationError, authorize_bootinfo, authorize_multiboot};
use crate::bootinfo::{ARCH_X86_64, BootInfo, MAGIC, MEM_REGION_SIZE, MemRegion, SIZE, VERSION};
use crate::guardian::boot::{
    BootSecurityConfig, BootTrustError, BootTrustSession, BuiltinDigest, DigestAlgorithm,
    ImageDescriptor, ImageFormat, ImageIdentity, ImageParams, KeyStore, MultibootHandoff,
    RecoveryPolicy, SignatureAlgorithm, TrustAnchorId, TrustState, VerificationMetadata,
};
use crate::memmap_norm::{Interval, MAX_OUT};

const LOAD: u64 = 0x10_0000;

fn image(bytes: &[u8]) -> ImageDescriptor {
    ImageDescriptor::new(
        ImageParams {
            format: ImageFormat::Elf64,
            size: bytes.len() as u64,
            load_addr: LOAD,
            entry_addr: LOAD + 0x20,
            exec_start: LOAD,
            exec_size: bytes.len() as u64,
            identity: ImageIdentity::new([0xA3; 32]),
        },
        VerificationMetadata::new(),
    )
    .unwrap()
}

fn strict_config() -> BootSecurityConfig {
    BootSecurityConfig::verified(
        &[ImageFormat::Elf64],
        &[SignatureAlgorithm::Ed25519],
        &[DigestAlgorithm::Sha256],
        RecoveryPolicy::Disabled,
        false,
        0,
    )
    .unwrap()
}

fn bytes() -> std::vec::Vec<u8> {
    (0..0x2000).map(|n| (n % 251) as u8).collect()
}

fn empty_keys() -> KeyStore {
    KeyStore::new(TrustAnchorId::new([0xA3; 16]))
}

#[test]
fn unsigned_multiboot_image_never_yields_authorization() {
    let bytes = bytes();
    let image = image(&bytes);
    let handoff = MultibootHandoff {
        kernel_start: LOAD,
        kernel_end: LOAD + bytes.len() as u64,
        entry: LOAD + 0x20,
    };
    let mut session = BootTrustSession::new(strict_config()).unwrap();
    let error = authorize_multiboot(
        &mut session,
        &handoff,
        &image,
        &bytes,
        &empty_keys(),
        &BuiltinDigest,
        &crate::guardian::boot::FailClosedVerifier,
    )
    .unwrap_err();
    assert_eq!(
        error,
        AuthorizationError::Rejected(BootTrustError::MissingEvidence)
    );
}

#[test]
fn mismatched_multiboot_handoff_is_rejected_before_verification() {
    let bytes = bytes();
    let image = image(&bytes);
    let handoff = MultibootHandoff {
        kernel_start: LOAD,
        kernel_end: LOAD + bytes.len() as u64,
        entry: LOAD + 0x40,
    };
    let mut session = BootTrustSession::new(strict_config()).unwrap();
    assert!(matches!(
        authorize_multiboot(
            &mut session,
            &handoff,
            &image,
            &bytes,
            &empty_keys(),
            &BuiltinDigest,
            &crate::guardian::boot::FailClosedVerifier,
        ),
        Err(AuthorizationError::Handoff(_))
    ));
    assert_eq!(session.state(), TrustState::Uninitialized);
}

#[test]
fn measure_only_never_yields_boot_authorization() {
    let bytes = bytes();
    let image = image(&bytes);
    let handoff = MultibootHandoff {
        kernel_start: LOAD,
        kernel_end: LOAD + bytes.len() as u64,
        entry: LOAD + 0x20,
    };
    let config = BootSecurityConfig::measure_only(
        &[ImageFormat::Elf64],
        &[DigestAlgorithm::Sha256],
    )
    .unwrap();
    let mut session = BootTrustSession::new(config).unwrap();
    assert_eq!(
        authorize_multiboot(
            &mut session,
            &handoff,
            &image,
            &bytes,
            &empty_keys(),
            &BuiltinDigest,
            &crate::guardian::boot::FailClosedVerifier,
        )
        .unwrap_err(),
        AuthorizationError::RestrictedMode
    );
}

#[test]
fn uefi_handoff_is_checked_before_unsigned_image_is_rejected() {
    let bytes = bytes();
    let image = image(&bytes);
    let info = BootInfo {
        magic: MAGIC,
        version: VERSION,
        total_size: (SIZE + MEM_REGION_SIZE) as u32,
        arch: ARCH_X86_64,
        flags: 0,
        memmap_paddr: 0x8000,
        memmap_count: 1,
        kernel_phys_start: LOAD,
        kernel_phys_end: LOAD + bytes.len() as u64,
        kernel_entry: LOAD + 0x20,
        framebuffer_paddr: 0,
        framebuffer_size: 0,
        rsdp_paddr: 0,
    };
    let regions = [MemRegion {
        start: 0x1000,
        size: 0x8000,
        kind: 1,
        _pad: 0,
    }];
    let mut scratch = [Interval::EMPTY; MAX_OUT];
    let mut session = BootTrustSession::new(strict_config()).unwrap();
    let error = authorize_bootinfo(
        &mut session,
        &info,
        &regions,
        &mut scratch,
        &image,
        &bytes,
        &empty_keys(),
        &BuiltinDigest,
        &crate::guardian::boot::FailClosedVerifier,
    )
    .unwrap_err();
    assert_eq!(
        error,
        AuthorizationError::Rejected(BootTrustError::MissingEvidence)
    );
}

#[test]
fn invalid_uefi_handoff_is_rejected_before_session_verification() {
    let bytes = bytes();
    let image = image(&bytes);
    let info = BootInfo {
        magic: MAGIC,
        version: VERSION,
        total_size: (SIZE + MEM_REGION_SIZE) as u32,
        arch: ARCH_X86_64,
        flags: 0,
        memmap_paddr: 0x8000,
        memmap_count: 1,
        kernel_phys_start: LOAD,
        kernel_phys_end: LOAD + bytes.len() as u64,
        kernel_entry: LOAD + 0x40,
        framebuffer_paddr: 0,
        framebuffer_size: 0,
        rsdp_paddr: 0,
    };
    let regions = [MemRegion {
        start: 0x1000,
        size: 0x8000,
        kind: 1,
        _pad: 0,
    }];
    let mut scratch = [Interval::EMPTY; MAX_OUT];
    let mut session = BootTrustSession::new(strict_config()).unwrap();
    assert!(matches!(
        authorize_bootinfo(
            &mut session,
            &info,
            &regions,
            &mut scratch,
            &image,
            &bytes,
            &empty_keys(),
            &BuiltinDigest,
            &crate::guardian::boot::FailClosedVerifier,
        ),
        Err(AuthorizationError::Handoff(_))
    ));
    assert_eq!(session.state(), TrustState::Uninitialized);
}
