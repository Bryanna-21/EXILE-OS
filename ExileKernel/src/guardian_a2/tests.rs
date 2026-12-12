//! GUARDIAN A2 host tests.
//! SPDX-License-Identifier: Apache-2.0
//!
//! EVIDENCE LEVEL: HOST tests only (std). They run the real production code
//! over a synthetic address space (`host_adapter::HostMemory`). They do not
//! boot anything, touch page tables, or use QEMU/hardware.
//!
//! A1 LIMIT: the production A1 cannot reach `Verified`, so the Verified
//! acceptance path of `validate_evidence` is tested on constructed
//! `A1Evidence` (a pure function); real `BootTrustSession` tests cover the
//! rejection paths and the real measure-only `Restricted` path.
//!
//! Hash vectors were produced independently with Python hashlib.

extern crate std;

use std::vec;
use std::vec::Vec;

use super::audit::{Invariant, check};
use super::baseline::{BaselineStore, Match, UpdateTicket};
use super::boundary::Boundary;
use super::enforcement::{Access, decide_access};
use super::error::A2Error as E;
use super::event::{EventKind, Severity};
use super::handoff::{A1Evidence, Grant, GrantLevel, validate_evidence};
use super::hash::{BINDING_INPUT_LEN, binding_digest, content_digest};
use super::host_adapter::HostMemory;
use super::journal::Journal;
use super::measurement::measure;
use super::monitor::{Monitor, Phase, Verdict};
use super::permissions::{Permissions, raw_is_wx};
use super::policy::{EnforcementMode as Mode, Policy, Violation};
use super::region::{Lifecycle, RegionKind, RegionSpec};
use super::registry::Registry;
use super::transitions::{apply, is_legal};
use super::trust_state::{Reason, RegionTrust as T, TrustRecord};
use super::types::{Digest256, Generation, JOURNAL_CAPACITY, MAX_REGIONS, RegionId};
use crate::guardian::boot::boot_config::BootSecurityConfig;
use crate::guardian::boot::digest::DigestAlgorithm;
use crate::guardian::boot::image::{
    ImageDescriptor, ImageFormat, ImageIdentity, ImageParams, VerificationMetadata,
};
use crate::guardian::boot::trust_anchor::TrustAnchorId;
use crate::guardian::boot::{
    BootDecision, BootTrustSession, BuiltinDigest, FailClosedVerifier, KeyStore, TrustState,
};

// ------------------------------------------------------------------ helpers

fn rid(n: u32) -> RegionId {
    RegionId::new(n).unwrap()
}

fn spec(id: u32, kind: RegionKind, start: u64, life: Lifecycle) -> RegionSpec {
    RegionSpec::new(
        rid(id),
        kind,
        Boundary::new(start, 4096).unwrap(),
        kind.required_permissions(),
        life,
    )
    .unwrap()
}

const TEXT: u64 = 0x10_0000;
const RODATA: u64 = 0x20_0000;
const DATA: u64 = 0x30_0000;

fn pattern(seed: u8) -> Vec<u8> {
    (0..4096usize)
        .map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed))
        .collect()
}

fn verified_grant() -> Grant {
    validate_evidence(
        &A1Evidence::for_test(
            TrustState::Verified,
            true,
            [7; 32],
            true,
            Some(Digest256([9; 32])),
        ),
        false,
    )
    .unwrap()
}

fn restricted_grant() -> Grant {
    validate_evidence(
        &A1Evidence::for_test(
            TrustState::Restricted,
            true,
            [8; 32],
            false,
            Some(Digest256([9; 32])),
        ),
        true,
    )
    .unwrap()
}

fn memory() -> HostMemory {
    let mut m = HostMemory::new();
    m.map(TEXT, pattern(1));
    m.map(RODATA, pattern(2));
    m.map(DATA, pattern(3));
    m
}

/// Dormant monitor with text (static), rodata (static), data (updatable).
fn dormant(mode: Mode) -> Monitor {
    let mut m = Monitor::new(mode);
    m.register(spec(1, RegionKind::KernelText, TEXT, Lifecycle::Static))
        .unwrap();
    m.register(spec(2, RegionKind::KernelRodata, RODATA, Lifecycle::Static))
        .unwrap();
    m.register(spec(3, RegionKind::KernelData, DATA, Lifecycle::Updatable))
        .unwrap();
    m
}

/// Active monitor, all three regions baselined (Trusted under a Verified grant).
fn trusted(mode: Mode) -> (Monitor, HostMemory) {
    let mut m = dormant(mode);
    let mem = memory();
    m.activate(verified_grant()).unwrap();
    for id in 1..=3 {
        m.establish_baseline(rid(id), &mem).unwrap();
    }
    (m, mem)
}

fn binding_of(m: &Monitor, id: u32, bytes: &[u8]) -> Digest256 {
    let s = *m.registry().get(rid(id)).unwrap();
    binding_digest(&s, &content_digest(bytes).unwrap()).unwrap()
}

fn hex(d: &Digest256) -> std::string::String {
    use std::fmt::Write;
    let mut s = std::string::String::new();
    for b in d.as_bytes() {
        write!(s, "{b:02x}").unwrap();
    }
    s
}

/// Bounded: appends critical events until the journal refuses (or twice its
/// capacity, so a broken journal cannot hang the test).
fn fill_with_unread_critical(m: &mut Monitor) {
    for _ in 0..JOURNAL_CAPACITY * 2 {
        let _ = m
            .journal
            .append(EventKind::ViolationModification, None, Generation::ZERO, 0);
    }
}

fn kinds(m: &Monitor) -> Vec<EventKind> {
    m.journal().iter().map(|e| e.kind()).collect()
}

// ------------------------------------------------------------- permissions

#[test]
fn permissions_validate_bits() {
    assert_eq!(Permissions::from_bits(0), Err(E::InvalidPermissions));
    assert_eq!(Permissions::from_bits(8), Err(E::InvalidPermissions));
    assert_eq!(Permissions::from_bits(0xFF), Err(E::InvalidPermissions));
    assert_eq!(Permissions::from_bits(1).unwrap(), Permissions::R);
    assert_eq!(Permissions::from_bits(3).unwrap(), Permissions::RW);
    assert_eq!(Permissions::from_bits(5).unwrap(), Permissions::RX);
    assert!(Permissions::from_bits(2).unwrap().writable());
    assert!(Permissions::from_bits(4).unwrap().executable());
}

#[test]
fn writable_executable_is_rejected_everywhere() {
    for bits in 0u8..=255 {
        let wx = bits & 2 != 0 && bits & 4 != 0;
        assert_eq!(raw_is_wx(bits), wx);
        if wx {
            let e = Permissions::from_bits(bits).unwrap_err();
            assert!(e == E::WritableExecutable || e == E::InvalidPermissions);
        }
    }
    assert_eq!(Permissions::from_bits(6), Err(E::WritableExecutable));
    assert_eq!(Permissions::from_bits(7), Err(E::WritableExecutable));
}

// ---------------------------------------------------------------- boundary

#[test]
fn boundary_validation() {
    assert_eq!(Boundary::new(0x1000, 0), Err(E::InvalidBoundary));
    assert_eq!(Boundary::new(0x1001, 4096), Err(E::Misaligned));
    assert_eq!(Boundary::new(0x1000, 4097), Err(E::Misaligned));
    assert_eq!(
        Boundary::new(0x1000, 256 * 1024 * 1024 + 4096),
        Err(E::RegionTooLarge)
    );
    assert_eq!(
        Boundary::new(u64::MAX - 4095, 8192),
        Err(E::BoundaryOverflow)
    );
    assert!(Boundary::new(u64::MAX - 8191, 4096).is_ok());
    assert_eq!(
        Boundary::new(u64::MAX - 4095, 4096),
        Err(E::BoundaryOverflow)
    );
    let b = Boundary::new(0x1000, 0x2000).unwrap();
    assert_eq!((b.start(), b.len(), b.end()), (0x1000, 0x2000, 0x3000));
    assert!(b.contains(0x1000) && b.contains(0x2FFF));
    assert!(!b.contains(0xFFF) && !b.contains(0x3000));
}

#[test]
fn boundary_overlap_rules() {
    let a = Boundary::new(0x1000, 0x2000).unwrap();
    assert!(a.overlaps(Boundary::new(0x2000, 0x1000).unwrap()));
    assert!(a.overlaps(a));
    assert!(a.overlaps(Boundary::new(0x0, 0x2000).unwrap()));
    // Adjacent ranges do not overlap.
    assert!(!a.overlaps(Boundary::new(0x3000, 0x1000).unwrap()));
    assert!(!a.overlaps(Boundary::new(0x0, 0x1000).unwrap()));
}

// ------------------------------------------------------------ region/ids

#[test]
fn region_id_zero_rejected() {
    assert_eq!(RegionId::new(0), Err(E::InvalidRegionId));
    assert_eq!(RegionId::new(5).unwrap().get(), 5);
}

#[test]
fn region_spec_enforces_kind_permissions_and_wx() {
    let b = Boundary::new(TEXT, 4096).unwrap();
    for (kind, ok) in [
        (RegionKind::KernelText, Permissions::RX),
        (RegionKind::KernelRodata, Permissions::R),
        (RegionKind::KernelData, Permissions::RW),
        (RegionKind::DescriptorTable, Permissions::R),
        (RegionKind::PageTable, Permissions::RW),
    ] {
        assert!(RegionSpec::new(rid(1), kind, b, ok, Lifecycle::Static).is_ok());
        for wrong in [Permissions::R, Permissions::RW, Permissions::RX] {
            if wrong != ok {
                assert_eq!(
                    RegionSpec::new(rid(1), kind, b, wrong, Lifecycle::Static),
                    Err(E::PermissionKindMismatch)
                );
            }
        }
    }
    // Executable regions cannot be Updatable in place.
    assert_eq!(
        RegionSpec::new(
            rid(1),
            RegionKind::KernelText,
            b,
            Permissions::RX,
            Lifecycle::Updatable
        ),
        Err(E::UpdateNotPermitted)
    );
}

// ---------------------------------------------------------------- registry

#[test]
fn registry_register_and_lookup() {
    let mut r = Registry::new();
    assert!(r.is_empty());
    let s1 = spec(1, RegionKind::KernelText, TEXT, Lifecycle::Static);
    let s2 = spec(2, RegionKind::KernelData, DATA, Lifecycle::Updatable);
    assert_eq!(r.register(s1), Ok(0));
    assert_eq!(r.register(s2), Ok(1));
    assert_eq!(r.len(), 2);
    assert_eq!(r.get(rid(2)), Some(&s2));
    assert_eq!(r.slot_of(rid(1)), Some(0));
    assert_eq!(r.get(rid(9)), None);
    assert_eq!(r.lookup_addr(TEXT + 4095), Some(&s1));
    assert_eq!(r.lookup_addr(TEXT + 4096), None);
    assert_eq!(r.iter().count(), 2);
    assert_eq!(r.get_slot(1), Some(&s2));
    assert_eq!(r.get_slot(5), None);
}

#[test]
fn registry_rejects_duplicates_and_overlaps() {
    let mut r = Registry::new();
    r.register(spec(1, RegionKind::KernelText, TEXT, Lifecycle::Static))
        .unwrap();
    assert_eq!(
        r.register(spec(1, RegionKind::KernelData, DATA, Lifecycle::Static)),
        Err(E::DuplicateRegion)
    );
    assert_eq!(
        r.register(spec(2, RegionKind::KernelData, TEXT, Lifecycle::Static)),
        Err(E::OverlappingRegion)
    );
    let wide = RegionSpec::new(
        rid(3),
        RegionKind::KernelData,
        Boundary::new(TEXT - 4096, 8192).unwrap(),
        Permissions::RW,
        Lifecycle::Static,
    )
    .unwrap();
    assert_eq!(r.register(wide), Err(E::OverlappingRegion));
    assert_eq!(r.len(), 1);
}

#[test]
fn registry_capacity_exhaustion_is_explicit() {
    let mut r = Registry::new();
    assert_eq!(r.capacity(), MAX_REGIONS);
    for i in 0..MAX_REGIONS as u32 {
        let start = TEXT + u64::from(i) * 4096;
        r.register(spec(
            i + 1,
            RegionKind::KernelData,
            start,
            Lifecycle::Static,
        ))
        .unwrap();
    }
    let start = TEXT + MAX_REGIONS as u64 * 4096;
    assert_eq!(
        r.register(spec(999, RegionKind::KernelData, start, Lifecycle::Static)),
        Err(E::RegistryFull)
    );
    assert_eq!(r.len(), MAX_REGIONS);
}

#[test]
fn registry_seal_blocks_registration() {
    let mut r = Registry::new();
    r.seal();
    assert!(r.is_sealed());
    assert_eq!(
        r.register(spec(1, RegionKind::KernelText, TEXT, Lifecycle::Static)),
        Err(E::RegistrySealed)
    );
}

// -------------------------------------------------------------------- hash

#[test]
fn content_digest_known_answers() {
    assert_eq!(
        hex(&content_digest(b"abc").unwrap()),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hex(&content_digest(&[0u8; 4096]).unwrap()),
        "ad7facb2586fc6e966c004d7d1d16b024f5805ff7cb47c7a85dabd8b48892ca7"
    );
}

#[test]
fn binding_digest_known_answers() {
    assert_eq!(BINDING_INPUT_LEN, 70);
    let text = spec(1, RegionKind::KernelText, TEXT, Lifecycle::Static);
    let c = content_digest(&[0u8; 4096]).unwrap();
    assert_eq!(
        hex(&binding_digest(&text, &c).unwrap()),
        "9aa97fc400eff015d3361cd701553ff41e6229a5ac5702342e932809d9fb5931"
    );
    let data = spec(2, RegionKind::KernelData, 0x20_0000, Lifecycle::Updatable);
    let bytes: Vec<u8> = (0..4096usize).map(|i| (i % 251) as u8).collect();
    let c2 = content_digest(&bytes).unwrap();
    assert_eq!(
        hex(&c2),
        "d67c656e01756650d77717b0839985a056ec28ffe174601d690fc407a2ceffca"
    );
    assert_eq!(
        hex(&binding_digest(&data, &c2).unwrap()),
        "798e98fca394c1d2ea8d90073a34c0743516bb9e456626c3405c96a0c5075bc9"
    );
}

#[test]
fn binding_is_bound_to_region_identity_and_location() {
    let c = content_digest(&[1u8; 4096]).unwrap();
    let a = spec(1, RegionKind::KernelData, DATA, Lifecycle::Static);
    let base = binding_digest(&a, &c).unwrap();
    assert_eq!(base, binding_digest(&a, &c).unwrap(), "deterministic");
    let other_id = spec(2, RegionKind::KernelData, DATA, Lifecycle::Static);
    let other_addr = spec(1, RegionKind::KernelData, DATA + 4096, Lifecycle::Static);
    let other_kind = spec(1, RegionKind::PageTable, DATA, Lifecycle::Static);
    for other in [other_id, other_addr, other_kind] {
        assert_ne!(base, binding_digest(&other, &c).unwrap());
    }
    assert_ne!(
        base,
        binding_digest(&a, &content_digest(&[2u8; 4096]).unwrap()).unwrap()
    );
}

// ------------------------------------------------------------- measurement

#[test]
fn measurement_matches_known_answer_and_detects_change() {
    let text = spec(1, RegionKind::KernelText, TEXT, Lifecycle::Static);
    let mut mem = HostMemory::new();
    mem.map(TEXT, vec![0u8; 4096]);
    let m = measure(&text, &mem).unwrap();
    assert_eq!(
        hex(&m.binding),
        "9aa97fc400eff015d3361cd701553ff41e6229a5ac5702342e932809d9fb5931"
    );
    assert_eq!(m.id, rid(1));
    assert_eq!(m, measure(&text, &mem).unwrap());
    for off in [0usize, 1, 2047, 4095] {
        let mut changed = HostMemory::new();
        changed.map(TEXT, vec![0u8; 4096]);
        changed.write(TEXT, off, 1);
        assert_ne!(
            measure(&text, &changed).unwrap().binding,
            m.binding,
            "offset {off}"
        );
    }
}

#[test]
fn measurement_failures_are_errors_never_matches() {
    let text = spec(1, RegionKind::KernelText, TEXT, Lifecycle::Static);
    let mut mem = HostMemory::new();
    assert_eq!(measure(&text, &mem), Err(E::MeasurementUnavailable));
    mem.map(TEXT, vec![0u8; 4096]);
    mem.set_readable(TEXT, false);
    assert_eq!(measure(&text, &mem), Err(E::MeasurementUnavailable));
    mem.set_readable(TEXT, true);
    mem.resize(TEXT, 4095);
    assert_eq!(measure(&text, &mem), Err(E::MeasurementUnavailable));
    mem.resize(TEXT, 8192);
    assert_eq!(measure(&text, &mem), Err(E::MeasurementUnavailable));
}

// ---------------------------------------------------------------- baseline

#[test]
fn baseline_establish_is_once_only() {
    let mut b = BaselineStore::new();
    assert!(b.get(0).is_none());
    b.establish(0, Digest256([1; 32])).unwrap();
    assert_eq!(b.establish(0, Digest256([2; 32])), Err(E::BaselineExists));
    assert_eq!(b.get(0).unwrap().current(), &Digest256([1; 32]));
    assert_eq!(
        b.establish(MAX_REGIONS, Digest256([1; 32])),
        Err(E::RegionNotFound)
    );
}

#[test]
fn baseline_cas_stage_commit_cancel() {
    let mut b = BaselineStore::new();
    let old = Digest256([1; 32]);
    let next = Digest256([2; 32]);
    b.establish(0, old).unwrap();
    let ticket = UpdateTicket {
        id: rid(1),
        expected_current: old,
        next,
    };
    let stale = UpdateTicket {
        id: rid(1),
        expected_current: Digest256([9; 32]),
        next,
    };
    assert_eq!(b.stage(0, &stale), Err(E::BaselineStale));
    assert_eq!(b.commit(0), Err(E::UpdateNotPending));
    assert_eq!(b.cancel(0), Err(E::UpdateNotPending));
    assert_eq!(b.classify(0, &next).unwrap(), Match::Neither);
    b.stage(0, &ticket).unwrap();
    assert_eq!(b.classify(0, &old).unwrap(), Match::Current);
    assert_eq!(b.classify(0, &next).unwrap(), Match::Pending);
    assert_eq!(b.classify(0, &Digest256([3; 32])).unwrap(), Match::Neither);
    b.cancel(0).unwrap();
    assert_eq!(b.classify(0, &next).unwrap(), Match::Neither);
    b.stage(0, &ticket).unwrap();
    b.commit(0).unwrap();
    let bl = b.get(0).unwrap();
    assert_eq!(bl.current(), &next);
    assert_eq!(bl.generation(), Generation::ZERO.next().unwrap());
    assert!(bl.pending().is_none());
    // The old value no longer authorises anything.
    assert_eq!(b.stage(0, &ticket), Err(E::BaselineStale));
    assert_eq!(b.stage(5, &ticket), Err(E::NoBaseline));
    assert_eq!(b.classify(5, &old), Err(E::NoBaseline));
}

// ------------------------------------------------------------- transitions

#[test]
fn transition_table_is_exact() {
    let legal = [
        (T::Unregistered, T::Pending),
        (T::Pending, T::Trusted),
        (T::Pending, T::Degraded),
        (T::Pending, T::Compromised),
        (T::Pending, T::Revoked),
        (T::Trusted, T::Degraded),
        (T::Trusted, T::Compromised),
        (T::Trusted, T::Revoked),
        (T::Degraded, T::Trusted),
        (T::Degraded, T::Compromised),
        (T::Degraded, T::Revoked),
        (T::Compromised, T::Revoked),
    ];
    let mut count = 0;
    for from in T::ALL {
        for to in T::ALL {
            let expect = legal.contains(&(from, to));
            assert_eq!(is_legal(from, to), expect, "{from:?} -> {to:?}");
            count += usize::from(expect);
        }
    }
    assert_eq!(count, legal.len());
}

#[test]
fn compromised_and_revoked_never_return_to_trusted() {
    for to in [
        T::Unregistered,
        T::Pending,
        T::Trusted,
        T::Degraded,
        T::Compromised,
    ] {
        assert!(!is_legal(T::Compromised, to), "Compromised -> {to:?}");
    }
    for to in T::ALL {
        assert!(!is_legal(T::Revoked, to), "Revoked -> {to:?}");
    }
    for from in T::ALL {
        assert!(!is_legal(from, from), "self transition {from:?}");
        assert!(!is_legal(from, T::Unregistered));
    }
}

#[test]
fn illegal_apply_leaves_record_unchanged() {
    let mut r = TrustRecord::new();
    assert_eq!(
        apply(&mut r, T::Trusted, Reason::BaselineEstablished),
        Err(E::IllegalTransition)
    );
    assert_eq!(
        (r.state(), r.generation(), r.reason()),
        (T::Unregistered, Generation::ZERO, None)
    );
    apply(&mut r, T::Pending, Reason::Registered).unwrap();
    apply(&mut r, T::Trusted, Reason::BaselineEstablished).unwrap();
    apply(&mut r, T::Compromised, Reason::UnauthorizedModification).unwrap();
    let saved_gen = r.generation();
    assert_eq!(
        apply(&mut r, T::Trusted, Reason::MeasurementMatched),
        Err(E::IllegalTransition)
    );
    assert_eq!((r.state(), r.generation()), (T::Compromised, saved_gen));
    assert_eq!(r.reason(), Some(Reason::UnauthorizedModification));
}

#[test]
fn generations_increase_strictly_per_transition() {
    let mut r = TrustRecord::new();
    let mut last = r.generation();
    for to in [
        T::Pending,
        T::Trusted,
        T::Degraded,
        T::Trusted,
        T::Compromised,
        T::Revoked,
    ] {
        apply(&mut r, to, Reason::MeasurementMatched).unwrap();
        assert!(r.generation() > last);
        last = r.generation();
    }
    assert_eq!(last.get(), 6);
}

#[test]
fn exhausted_generation_still_records_compromise_but_grants_nothing() {
    let mut r = TrustRecord::new();
    apply(&mut r, T::Pending, Reason::Registered).unwrap();
    apply(&mut r, T::Trusted, Reason::BaselineEstablished).unwrap();
    r.generation = Generation::MAX;
    assert_eq!(
        apply(&mut r, T::Degraded, Reason::MeasurementUnavailable),
        Err(E::GenerationExhausted)
    );
    assert_eq!(r.state(), T::Trusted);
    apply(&mut r, T::Compromised, Reason::UnauthorizedModification).unwrap();
    assert_eq!(
        (r.state(), r.generation()),
        (T::Compromised, Generation::MAX)
    );
    assert!(Generation::MAX.next().is_none());
}

// ------------------------------------------------------- policy/enforcement

#[test]
fn policy_response_is_deterministic_and_total() {
    for mode in [Mode::AuditOnly, Mode::Enforce] {
        let p = Policy::new(mode);
        for v in [
            Violation::UnauthorizedModification,
            Violation::PermissionDrift,
            Violation::WritableExecutableObserved,
        ] {
            let r = p.respond(v);
            assert_eq!(r.target, T::Compromised);
            assert_eq!(r.escalate, mode == Mode::Enforce);
            assert_eq!(r, p.respond(v));
        }
        let u = p.respond(Violation::MeasurementUnavailable);
        assert_eq!((u.target, u.escalate), (T::Degraded, false));
    }
}

#[test]
fn policy_mode_changes_cannot_bypass_trust_state() {
    let mut p = Policy::new(Mode::Enforce);
    assert_eq!(
        p.set_mode(Mode::AuditOnly, true),
        Err(E::PolicyChangeDenied)
    );
    assert_eq!(p.mode(), Mode::Enforce);
    assert_eq!(p.generation(), Generation::ZERO);
    p.set_mode(Mode::AuditOnly, false).unwrap();
    assert_eq!((p.mode(), p.generation().get()), (Mode::AuditOnly, 1));
    p.set_mode(Mode::AuditOnly, true).unwrap();
    assert_eq!(
        p.generation().get(),
        1,
        "no-op change does not bump generation"
    );
    p.set_mode(Mode::Enforce, true).unwrap();
    assert_eq!((p.mode(), p.generation().get()), (Mode::Enforce, 2));
}

#[test]
fn access_table_is_exact() {
    for mode in [Mode::AuditOnly, Mode::Enforce] {
        assert_eq!(decide_access(T::Trusted, mode), Access::Allow);
        for s in [T::Unregistered, T::Compromised, T::Revoked] {
            assert_eq!(decide_access(s, mode), Access::Deny, "{s:?} {mode:?}");
        }
    }
    for s in [T::Pending, T::Degraded] {
        assert_eq!(decide_access(s, Mode::Enforce), Access::Deny);
        assert_eq!(decide_access(s, Mode::AuditOnly), Access::AllowAudited);
    }
}

// ----------------------------------------------------------------- journal

fn push(j: &mut Journal, kind: EventKind) -> Result<u64, E> {
    j.append(kind, None, Generation::ZERO, 0)
}

#[test]
fn journal_orders_and_numbers_events() {
    let mut j = Journal::new();
    assert!(j.is_empty());
    for i in 0..5u64 {
        assert_eq!(push(&mut j, EventKind::StateChanged), Ok(i));
    }
    let seqs: Vec<u64> = j.iter().map(|e| e.seq()).collect();
    assert_eq!(seqs, vec![0, 1, 2, 3, 4]);
    assert_eq!(j.get_by_seq(3).unwrap().seq(), 3);
    assert!(j.get_by_seq(99).is_none());
    assert_eq!(
        (j.len(), j.next_seq(), j.capacity()),
        (5, 5, JOURNAL_CAPACITY)
    );
}

#[test]
fn journal_overflow_evicts_oldest_noncritical_and_counts() {
    let mut j = Journal::new();
    for _ in 0..JOURNAL_CAPACITY {
        push(&mut j, EventKind::StateChanged).unwrap();
    }
    assert_eq!(
        push(&mut j, EventKind::StateChanged),
        Ok(JOURNAL_CAPACITY as u64)
    );
    assert_eq!(
        (j.len(), j.evicted(), j.refused()),
        (JOURNAL_CAPACITY, 1, 0)
    );
    assert_eq!(
        j.iter().next().unwrap().seq(),
        1,
        "oldest dropped, order kept"
    );
    let seqs: Vec<u64> = j.iter().map(|e| e.seq()).collect();
    assert!(seqs.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn journal_never_overwrites_unread_critical_events() {
    let mut j = Journal::new();
    for _ in 0..JOURNAL_CAPACITY {
        push(&mut j, EventKind::ViolationModification).unwrap();
    }
    assert_eq!(j.unread_critical(), JOURNAL_CAPACITY);
    assert_eq!(
        push(&mut j, EventKind::ViolationModification),
        Err(E::JournalFull)
    );
    assert_eq!(push(&mut j, EventKind::StateChanged), Err(E::JournalFull));
    assert_eq!(
        (j.evicted(), j.refused(), j.len()),
        (0, 2, JOURNAL_CAPACITY)
    );
    assert_eq!(j.iter().next().unwrap().seq(), 0);
    assert_eq!(
        j.next_seq(),
        JOURNAL_CAPACITY as u64,
        "refused events take no sequence"
    );
}

#[test]
fn journal_acknowledged_critical_events_become_evictable() {
    let mut j = Journal::new();
    for _ in 0..JOURNAL_CAPACITY {
        push(&mut j, EventKind::ViolationPermission).unwrap();
    }
    j.acknowledge_through(9).unwrap();
    assert_eq!(j.unread_critical(), JOURNAL_CAPACITY - 10);
    push(&mut j, EventKind::ViolationPermission).unwrap();
    assert_eq!(j.iter().next().unwrap().seq(), 1);
    assert_eq!(j.evicted(), 1);
    // Cannot acknowledge the future, and acknowledgement never regresses.
    assert_eq!(
        j.acknowledge_through(10_000),
        Err(E::JournalSequenceExhausted)
    );
    j.acknowledge_through(2).unwrap();
    assert_eq!(j.acked_next(), 10);
}

#[test]
fn journal_prefers_noncritical_victim_over_old_critical() {
    let mut j = Journal::new();
    push(&mut j, EventKind::ViolationModification).unwrap();
    for _ in 1..JOURNAL_CAPACITY {
        push(&mut j, EventKind::StateChanged).unwrap();
    }
    push(&mut j, EventKind::StateChanged).unwrap();
    assert_eq!(
        j.iter().next().unwrap().kind(),
        EventKind::ViolationModification
    );
    assert_eq!(j.unread_critical(), 1);
}

#[test]
fn journal_sequence_exhaustion_is_an_error_without_mutation() {
    let mut j = Journal::new();
    j.set_next_seq_for_test(u64::MAX);
    assert_eq!(
        push(&mut j, EventKind::StateChanged),
        Err(E::JournalSequenceExhausted)
    );
    assert_eq!((j.len(), j.next_seq()), (0, u64::MAX));
}

#[test]
fn event_severities() {
    use EventKind::*;
    for k in [ViolationModification, ViolationPermission, RegionRevoked] {
        assert_eq!(k.severity(), Severity::Critical);
    }
    for k in [
        MeasurementUnavailable,
        BaselineUpdateDenied,
        PolicyChanged,
        PolicyChangeDenied,
    ] {
        assert_eq!(k.severity(), Severity::Warning);
    }
    for k in [
        RegionRegistered,
        Activated,
        BaselineEstablished,
        BaselineStaged,
        BaselineCommitted,
        MeasurementMatched,
        StateChanged,
    ] {
        assert_eq!(k.severity(), Severity::Info);
    }
}

// ----------------------------------------------------------------- handoff

fn evidence(state: TrustState) -> A1Evidence {
    A1Evidence::for_test(
        state,
        true,
        [5; 32],
        state == TrustState::Verified,
        Some(Digest256([6; 32])),
    )
}

#[test]
fn handoff_accepts_only_verified_or_explicitly_allowed_restricted() {
    for s in TrustState::ALL {
        let strict = validate_evidence(&evidence(s), false);
        let loose = validate_evidence(&evidence(s), true);
        match s {
            TrustState::Verified => {
                assert_eq!(strict.unwrap().level(), GrantLevel::Verified);
                assert_eq!(loose.unwrap().level(), GrantLevel::Verified);
            }
            TrustState::Restricted => {
                assert_eq!(strict.unwrap_err(), E::HandoffRestrictedNotAllowed);
                assert_eq!(loose.unwrap().level(), GrantLevel::Restricted);
            }
            _ => {
                assert_eq!(strict.unwrap_err(), E::HandoffA1NotVerified, "{s:?}");
                assert_eq!(loose.unwrap_err(), E::HandoffA1NotVerified, "{s:?}");
            }
        }
    }
}

#[test]
fn handoff_rejects_broken_or_inconsistent_evidence() {
    for s in TrustState::ALL {
        let mut e = A1Evidence::for_test(
            s,
            false,
            [5; 32],
            s == TrustState::Verified,
            Some(Digest256([6; 32])),
        );
        assert_eq!(
            validate_evidence(&e, true).unwrap_err(),
            E::HandoffChainBroken
        );
    }
    let mut e = A1Evidence::for_test(
        TrustState::Verified,
        true,
        [5; 32],
        false,
        Some(Digest256([6; 32])),
    );
    assert_eq!(
        validate_evidence(&e, true).unwrap_err(),
        E::HandoffEvidenceMissing
    );
    let mut e = A1Evidence::for_test(TrustState::Verified, true, [5; 32], true, None);
    assert_eq!(
        validate_evidence(&e, true).unwrap_err(),
        E::HandoffEvidenceMissing
    );
    let mut e = A1Evidence::for_test(
        TrustState::Restricted,
        true,
        [5; 32],
        true,
        Some(Digest256([6; 32])),
    );
    assert_eq!(
        validate_evidence(&e, true).unwrap_err(),
        E::HandoffEvidenceMissing
    );
}

#[test]
fn handoff_grant_carries_the_a1_chain_head() {
    let g = validate_evidence(&evidence(TrustState::Verified), false).unwrap();
    assert_eq!(g.chain_head(), &[5; 32]);
    assert_eq!(g.image_digest(), Some(&Digest256([6; 32])));
}

fn a1_params() -> ImageParams {
    ImageParams {
        format: ImageFormat::Elf64,
        size: 4096,
        load_addr: 0x10_0000,
        entry_addr: 0x10_0020,
        exec_start: 0x10_0000,
        exec_size: 4096,
        identity: ImageIdentity::new([0x42; 32]),
    }
}

fn a1_keys() -> KeyStore {
    KeyStore::new(TrustAnchorId::new([3; 16]))
}

#[test]
fn real_a1_sessions_never_yield_a_verified_grant() {
    // Fresh session: Uninitialized.
    let cfg = BootSecurityConfig::measure_only(&[ImageFormat::Elf64], &[DigestAlgorithm::Sha256])
        .unwrap();
    let fresh = BootTrustSession::new(cfg).unwrap();
    let ev = A1Evidence::from_session(&fresh);
    assert_eq!(ev.state(), TrustState::Uninitialized);
    assert_eq!(
        validate_evidence(&ev, true).unwrap_err(),
        E::HandoffA1NotVerified
    );

    // Strict config with the production (fail-closed) verifier: Rejected.
    let strict = BootSecurityConfig::verified(
        &[ImageFormat::Elf64],
        &[crate::guardian::boot::SignatureAlgorithm::Ed25519],
        &[DigestAlgorithm::Sha256],
        crate::guardian::boot::RecoveryPolicy::Disabled,
        true,
        0,
    )
    .unwrap();
    let desc = ImageDescriptor::new(a1_params(), VerificationMetadata::new()).unwrap();
    let bytes = vec![0xA5u8; 4096];
    let mut s = BootTrustSession::new(strict).unwrap();
    let d = s.evaluate(
        &desc,
        &bytes,
        &a1_keys(),
        &BuiltinDigest,
        &FailClosedVerifier,
    );
    assert!(matches!(d, BootDecision::Halt(_)));
    let ev = A1Evidence::from_session(&s);
    assert_eq!(ev.state(), TrustState::Rejected);
    assert_eq!(
        validate_evidence(&ev, true).unwrap_err(),
        E::HandoffA1NotVerified
    );
}

#[test]
fn real_measure_only_session_yields_only_a_restricted_grant() {
    let cfg = BootSecurityConfig::measure_only(&[ImageFormat::Elf64], &[DigestAlgorithm::Sha256])
        .unwrap();
    let desc = ImageDescriptor::new(a1_params(), VerificationMetadata::new()).unwrap();
    let bytes = vec![0xA5u8; 4096];
    let mut s = BootTrustSession::new(cfg).unwrap();
    let d = s.evaluate(
        &desc,
        &bytes,
        &a1_keys(),
        &BuiltinDigest,
        &FailClosedVerifier,
    );
    assert_eq!(d, BootDecision::ProceedRestricted);
    let ev = A1Evidence::from_session(&s);
    assert_eq!(ev.state(), TrustState::Restricted);
    assert!(ev.chain_ok() && !ev.verified_result_seen());
    assert_eq!(ev.chain_head(), s.log().chain_head());
    assert_eq!(
        validate_evidence(&ev, false).unwrap_err(),
        E::HandoffRestrictedNotAllowed
    );
    let g = validate_evidence(&ev, true).unwrap();
    assert_eq!(g.level(), GrantLevel::Restricted);

    // A monitor activated from it can never reach Trusted.
    let mut m = dormant(Mode::Enforce);
    m.activate(g).unwrap();
    let mem = memory();
    m.establish_baseline(rid(1), &mem).unwrap();
    assert_eq!(m.trust_of(rid(1)), Some(T::Degraded));
    assert_eq!(check(&m), Ok(()));
}

// ----------------------------------------------------------------- monitor

#[test]
fn monitor_is_dormant_and_refuses_everything_until_activated() {
    let mut m = dormant(Mode::Enforce);
    let mem = memory();
    assert_eq!(m.phase(), Phase::Dormant);
    assert_eq!(m.establish_baseline(rid(1), &mem), Err(E::NotActivated));
    assert_eq!(m.verify(rid(1), &mem), Err(E::NotActivated));
    assert_eq!(m.observe_permissions(rid(1), 5), Err(E::NotActivated));
    let t = UpdateTicket {
        id: rid(3),
        expected_current: Digest256::ZERO,
        next: Digest256::ZERO,
    };
    assert_eq!(m.authorize_update(t), Err(E::NotActivated));
    assert_eq!(m.cancel_update(rid(3)), Err(E::NotActivated));
    assert_eq!(m.decide_access(rid(1)), Access::Deny);
    for id in 1..=3 {
        assert_eq!(m.trust_of(rid(id)), Some(T::Pending));
    }
    assert!(m.grant().is_none());
    assert_eq!(check(&m), Ok(()));
}

#[test]
fn activation_is_one_way_and_seals_the_registry() {
    let mut m = dormant(Mode::Enforce);
    m.activate(verified_grant()).unwrap();
    assert_eq!(m.phase(), Phase::Active);
    assert_eq!(m.activate(verified_grant()), Err(E::AlreadyActivated));
    assert_eq!(
        m.register(spec(
            9,
            RegionKind::KernelData,
            0x40_0000,
            Lifecycle::Static
        )),
        Err(E::RegistrySealed)
    );
    assert!(kinds(&m).contains(&EventKind::Activated));
}

#[test]
fn baseline_establishment_grants_trust_once() {
    let (mut m, mem) = trusted(Mode::Enforce);
    for id in 1..=3 {
        assert_eq!(m.trust_of(rid(id)), Some(T::Trusted));
        assert_eq!(m.decide_access(rid(id)), Access::Allow);
        assert_eq!(m.establish_baseline(rid(id), &mem), Err(E::RegionNotReady));
    }
    assert_eq!(m.establish_baseline(rid(77), &mem), Err(E::RegionNotFound));
    assert_eq!(check(&m), Ok(()));
}

#[test]
fn unmodified_regions_verify_clean() {
    let (mut m, mem) = trusted(Mode::Enforce);
    for id in 1..=3 {
        assert_eq!(m.verify(rid(id), &mem), Ok(Verdict::Matched));
    }
    let s = m.verify_all(&mem);
    assert_eq!(
        (s.matched, s.compromised, s.degraded, s.skipped),
        (3, 0, 0, 0)
    );
    assert!(s.is_clean());
}

#[test]
fn unauthorized_modification_compromises_and_escalates_in_enforce() {
    let (mut m, mut mem) = trusted(Mode::Enforce);
    mem.write(TEXT, 100, 0xFF);
    assert_eq!(
        m.verify(rid(1), &mem),
        Ok(Verdict::Compromised { escalate: true })
    );
    assert_eq!(m.trust_of(rid(1)), Some(T::Compromised));
    assert_eq!(m.decide_access(rid(1)), Access::Deny);
    assert_eq!(
        m.trust_of(rid(2)),
        Some(T::Trusted),
        "other regions unaffected"
    );
    let crit: Vec<_> = m.journal().iter().filter(|e| e.is_critical()).collect();
    assert_eq!(crit.len(), 1);
    assert_eq!(crit[0].kind(), EventKind::ViolationModification);
    assert_eq!(crit[0].region(), Some(rid(1)));
    assert_eq!(check(&m), Ok(()));
}

#[test]
fn audit_only_records_compromise_without_escalation_and_still_denies() {
    let (mut m, mut mem) = trusted(Mode::AuditOnly);
    mem.write(RODATA, 0, 0xEE);
    assert_eq!(
        m.verify(rid(2), &mem),
        Ok(Verdict::Compromised { escalate: false })
    );
    assert_eq!(m.trust_of(rid(2)), Some(T::Compromised));
    assert_eq!(
        m.decide_access(rid(2)),
        Access::Deny,
        "audit-only never allows compromised"
    );
}

#[test]
fn compromised_regions_are_never_restored() {
    let (mut m, mut mem) = trusted(Mode::Enforce);
    let original = pattern(1);
    mem.write(TEXT, 5, 0x00);
    m.verify(rid(1), &mem).unwrap();
    // Content put back exactly as the baseline: still Compromised.
    mem.map(TEXT, original);
    assert_eq!(m.verify(rid(1), &mem), Err(E::RegionCompromised));
    assert_eq!(
        m.establish_baseline(rid(1), &mem),
        Err(E::RegionCompromised)
    );
    assert_eq!(m.trust_of(rid(1)), Some(T::Compromised));
    let t = UpdateTicket {
        id: rid(1),
        expected_current: Digest256::ZERO,
        next: Digest256::ZERO,
    };
    assert_eq!(m.authorize_update(t), Err(E::UpdateNotPermitted));
    assert_eq!(m.set_mode(Mode::AuditOnly), Err(E::PolicyChangeDenied));
    assert_eq!(m.decide_access(rid(1)), Access::Deny);
}

#[test]
fn unavailable_measurement_degrades_then_recovers_only_on_a_match() {
    let (mut m, mut mem) = trusted(Mode::Enforce);
    mem.set_readable(DATA, false);
    assert_eq!(m.verify(rid(3), &mem), Ok(Verdict::Degraded));
    assert_eq!(m.trust_of(rid(3)), Some(T::Degraded));
    assert_eq!(m.decide_access(rid(3)), Access::Deny);
    // Still unreadable: stays Degraded, never becomes Trusted.
    assert_eq!(m.verify(rid(3), &mem), Ok(Verdict::Degraded));
    assert_eq!(m.trust_of(rid(3)), Some(T::Degraded));
    // Readable but modified: Compromised, not recovered.
    mem.set_readable(DATA, true);
    mem.write(DATA, 9, 0x55);
    assert_eq!(
        m.verify(rid(3), &mem),
        Ok(Verdict::Compromised { escalate: true })
    );
    // A second region recovers cleanly on an exact match.
    mem.set_readable(RODATA, false);
    m.verify(rid(2), &mem).unwrap();
    assert_eq!(m.trust_of(rid(2)), Some(T::Degraded));
    mem.set_readable(RODATA, true);
    assert_eq!(m.verify(rid(2), &mem), Ok(Verdict::Matched));
    assert_eq!(m.trust_of(rid(2)), Some(T::Trusted));
    assert_eq!(check(&m), Ok(()));
}

#[test]
fn audit_only_tolerates_degraded_with_audit() {
    let (mut m, mut mem) = trusted(Mode::AuditOnly);
    mem.set_readable(TEXT, false);
    m.verify(rid(1), &mem).unwrap();
    assert_eq!(m.decide_access(rid(1)), Access::AllowAudited);
}

#[test]
fn lying_view_length_is_a_degrade_not_a_match() {
    let (mut m, mut mem) = trusted(Mode::Enforce);
    mem.resize(TEXT, 4000);
    assert_eq!(m.verify(rid(1), &mem), Ok(Verdict::Degraded));
    assert_eq!(m.trust_of(rid(1)), Some(T::Degraded));
}

#[test]
fn restricted_grant_never_reaches_trusted() {
    let mut m = dormant(Mode::Enforce);
    let mem = memory();
    m.activate(restricted_grant()).unwrap();
    for id in 1..=3 {
        m.establish_baseline(rid(id), &mem).unwrap();
        assert_eq!(m.trust_of(rid(id)), Some(T::Degraded));
        assert_eq!(m.verify(rid(id), &mem), Ok(Verdict::Matched));
        assert_eq!(
            m.trust_of(rid(id)),
            Some(T::Degraded),
            "ceiling holds on match"
        );
        assert_eq!(m.decide_access(rid(id)), Access::Deny);
    }
    let t = UpdateTicket {
        id: rid(3),
        expected_current: Digest256::ZERO,
        next: Digest256::ZERO,
    };
    assert_eq!(m.authorize_update(t), Err(E::RegionNotReady));
    assert_eq!(check(&m), Ok(()));
}

#[test]
fn authorised_update_commits_exactly_once() {
    let (mut m, mut mem) = trusted(Mode::Enforce);
    let old = *m.baseline_of(rid(3)).unwrap().current();
    let new_bytes = pattern(99);
    let next = binding_of(&m, 3, &new_bytes);
    let ticket = UpdateTicket {
        id: rid(3),
        expected_current: old,
        next,
    };
    m.authorize_update(ticket).unwrap();
    // Before the change, memory still matches the old baseline.
    assert_eq!(m.verify(rid(3), &mem), Ok(Verdict::Matched));
    mem.map(DATA, new_bytes);
    // (HostMemory::map appends; rebuild a clean view with the new content.)
    let mut view = HostMemory::new();
    view.map(TEXT, pattern(1));
    view.map(RODATA, pattern(2));
    view.map(DATA, pattern(99));
    assert_eq!(m.verify(rid(3), &view), Ok(Verdict::UpdateCommitted));
    assert_eq!(m.trust_of(rid(3)), Some(T::Trusted));
    let b = m.baseline_of(rid(3)).unwrap();
    assert_eq!((b.current(), b.generation().get()), (&next, 1));
    assert!(kinds(&m).contains(&EventKind::BaselineCommitted));
    // Same content again simply matches the new baseline; the old one does not.
    assert_eq!(m.verify(rid(3), &view), Ok(Verdict::Matched));
    assert_eq!(
        m.verify(rid(3), &mem),
        Ok(Verdict::Compromised { escalate: true })
    );
}

#[test]
fn modification_that_is_not_the_authorised_one_is_compromise() {
    let (mut m, _mem) = trusted(Mode::Enforce);
    let old = *m.baseline_of(rid(3)).unwrap().current();
    let next = binding_of(&m, 3, &pattern(99));
    m.authorize_update(UpdateTicket {
        id: rid(3),
        expected_current: old,
        next,
    })
    .unwrap();
    let mut view = HostMemory::new();
    view.map(TEXT, pattern(1));
    view.map(RODATA, pattern(2));
    view.map(DATA, pattern(98));
    assert_eq!(
        m.verify(rid(3), &view),
        Ok(Verdict::Compromised { escalate: true })
    );
    assert!(
        m.baseline_of(rid(3)).unwrap().pending().is_none(),
        "staged update dropped"
    );
    assert_eq!(m.baseline_of(rid(3)).unwrap().generation().get(), 0);
    assert_eq!(check(&m), Ok(()));
}

#[test]
fn baseline_replacement_is_restricted() {
    let (mut m, _mem) = trusted(Mode::Enforce);
    let cur = *m.baseline_of(rid(3)).unwrap().current();
    let next = binding_of(&m, 3, &pattern(99));
    // Static regions can never be updated.
    let t1 = UpdateTicket {
        id: rid(1),
        expected_current: *m.baseline_of(rid(1)).unwrap().current(),
        next,
    };
    assert_eq!(m.authorize_update(t1), Err(E::UpdateNotPermitted));
    // Wrong expected baseline (a caller that does not know it) is refused.
    let t2 = UpdateTicket {
        id: rid(3),
        expected_current: Digest256([0xEE; 32]),
        next,
    };
    assert_eq!(m.authorize_update(t2), Err(E::BaselineStale));
    // Unknown region.
    let t3 = UpdateTicket {
        id: rid(42),
        expected_current: cur,
        next,
    };
    assert_eq!(m.authorize_update(t3), Err(E::RegionNotFound));
    assert!(m.baseline_of(rid(3)).unwrap().pending().is_none());
    assert_eq!(m.baseline_of(rid(3)).unwrap().current(), &cur);
    let denied = kinds(&m)
        .into_iter()
        .filter(|k| *k == EventKind::BaselineUpdateDenied)
        .count();
    assert_eq!(denied, 2);
    // A valid stage can be cancelled, and cancel without stage is an error.
    m.authorize_update(UpdateTicket {
        id: rid(3),
        expected_current: cur,
        next,
    })
    .unwrap();
    m.cancel_update(rid(3)).unwrap();
    assert_eq!(m.cancel_update(rid(3)), Err(E::UpdateNotPending));
}

#[test]
fn permission_observation_detects_drift_and_wx() {
    let (mut m, _mem) = trusted(Mode::Enforce);
    assert_eq!(m.observe_permissions(rid(1), 5), Ok(Verdict::Matched));
    assert_eq!(
        m.observe_permissions(rid(2), 6),
        Ok(Verdict::Compromised { escalate: true })
    );
    assert_eq!(m.trust_of(rid(2)), Some(T::Compromised));
    assert_eq!(m.observe_permissions(rid(2), 1), Err(E::RegionCompromised));
    assert_eq!(
        m.observe_permissions(rid(3), 7),
        Ok(Verdict::Compromised { escalate: true })
    );
    assert_eq!(
        m.observe_permissions(rid(1), 3),
        Ok(Verdict::Compromised { escalate: true })
    );
    let perm = kinds(&m)
        .into_iter()
        .filter(|k| *k == EventKind::ViolationPermission)
        .count();
    assert_eq!(perm, 3);
}

#[test]
fn every_raw_permission_value_is_handled_deterministically() {
    for bits in 0u8..=255 {
        let (mut m, _mem) = trusted(Mode::Enforce);
        let r = m.observe_permissions(rid(1), bits);
        if bits == 5 {
            assert_eq!(r, Ok(Verdict::Matched), "bits {bits}");
            assert_eq!(m.trust_of(rid(1)), Some(T::Trusted));
        } else {
            assert_eq!(
                r,
                Ok(Verdict::Compromised { escalate: true }),
                "bits {bits}"
            );
            assert_eq!(m.trust_of(rid(1)), Some(T::Compromised));
        }
        assert_eq!(check(&m), Ok(()));
    }
}

#[test]
fn revocation_is_final() {
    let (mut m, mem) = trusted(Mode::Enforce);
    m.revoke(rid(1)).unwrap();
    assert_eq!(m.trust_of(rid(1)), Some(T::Revoked));
    assert_eq!(m.revoke(rid(1)), Err(E::IllegalTransition));
    assert_eq!(m.verify(rid(1), &mem), Err(E::RegionRevoked));
    assert_eq!(m.establish_baseline(rid(1), &mem), Err(E::RegionRevoked));
    assert_eq!(m.decide_access(rid(1)), Access::Deny);
    assert!(kinds(&m).contains(&EventKind::RegionRevoked));
    // Compromised -> Revoked is the one legal exit.
    let (mut m2, mut mem2) = trusted(Mode::Enforce);
    mem2.write(TEXT, 0, 9);
    m2.verify(rid(1), &mem2).unwrap();
    m2.revoke(rid(1)).unwrap();
    assert_eq!(m2.trust_of(rid(1)), Some(T::Revoked));
    // Revoking a still-Pending region in a dormant monitor is allowed.
    let mut d = dormant(Mode::Enforce);
    d.revoke(rid(2)).unwrap();
    assert_eq!(d.trust_of(rid(2)), Some(T::Revoked));
    assert_eq!(check(&d), Ok(()));
}

#[test]
fn mode_changes_are_journaled_and_denied_while_compromised() {
    let (mut m, mut mem) = trusted(Mode::Enforce);
    m.set_mode(Mode::AuditOnly).unwrap();
    m.set_mode(Mode::Enforce).unwrap();
    assert_eq!(m.policy().generation().get(), 2);
    mem.write(TEXT, 1, 1);
    m.verify(rid(1), &mem).unwrap();
    assert_eq!(m.set_mode(Mode::AuditOnly), Err(E::PolicyChangeDenied));
    assert_eq!(m.policy().mode(), Mode::Enforce);
    let k = kinds(&m);
    assert_eq!(
        k.iter().filter(|x| **x == EventKind::PolicyChanged).count(),
        2
    );
    assert_eq!(
        k.iter()
            .filter(|x| **x == EventKind::PolicyChangeDenied)
            .count(),
        1
    );
}

#[test]
fn journal_exhaustion_is_observable_and_fails_closed() {
    let (mut m, mut mem) = trusted(Mode::Enforce);
    // Fill the journal with unread critical events (evicting all Info ones).
    fill_with_unread_critical(&mut m);
    assert_eq!(m.journal().unread_critical(), JOURNAL_CAPACITY);
    mem.write(TEXT, 3, 0x77);
    let r = m.verify(rid(1), &mem);
    assert_eq!(r, Err(E::JournalFull), "failure to journal is surfaced");
    assert_eq!(
        m.trust_of(rid(1)),
        Some(T::Compromised),
        "state still records the violation"
    );
    assert!(m.journal_fault());
    // Fault in Enforce mode denies even regions that are still Trusted.
    assert_eq!(m.trust_of(rid(2)), Some(T::Trusted));
    assert_eq!(m.decide_access(rid(2)), Access::Deny);
    // Acknowledging frees room; evidence is not silently lost before that.
    let last = m.journal().next_seq() - 1;
    m.journal_mut_acknowledge(last).unwrap();
    assert_eq!(m.verify(rid(2), &mem), Ok(Verdict::Matched));
}

#[test]
fn sweep_surfaces_errors_and_still_visits_every_region() {
    let (mut m, mut mem) = trusted(Mode::Enforce);
    fill_with_unread_critical(&mut m);
    mem.write(TEXT, 3, 0x77);
    mem.write(RODATA, 3, 0x77);
    let s = m.verify_all(&mem);
    assert_eq!(s.first_error, Some(E::JournalFull));
    assert!(!s.is_clean());
    assert_eq!(m.trust_of(rid(1)), Some(T::Compromised));
    assert_eq!(
        m.trust_of(rid(2)),
        Some(T::Compromised),
        "sweep continued past the error"
    );
}

#[test]
fn unknown_and_zero_inputs_are_rejected() {
    let (mut m, mem) = trusted(Mode::Enforce);
    assert_eq!(m.verify(rid(500), &mem), Err(E::RegionNotFound));
    assert_eq!(m.observe_permissions(rid(500), 5), Err(E::RegionNotFound));
    assert_eq!(m.revoke(rid(500)), Err(E::RegionNotFound));
    assert_eq!(m.trust_of(rid(500)), None);
    assert_eq!(m.decide_access(rid(500)), Access::Deny);
    assert!(m.record_of(rid(500)).is_none());
    assert!(m.baseline_of(rid(500)).is_none());
}

// ---------------------------------------------------------------- snapshot

#[test]
fn snapshots_are_consistent_and_fingerprints_track_state() {
    let mut m = dormant(Mode::Enforce);
    let s0 = m.snapshot();
    assert!(s0.is_consistent());
    assert_eq!((s0.regions, s0.by_state[1], s0.grant), (3, 3, None));
    let f0 = s0.fingerprint().unwrap();
    assert_eq!(f0, m.snapshot().fingerprint().unwrap(), "deterministic");

    let mem = memory();
    m.activate(verified_grant()).unwrap();
    for id in 1..=3 {
        m.establish_baseline(rid(id), &mem).unwrap();
    }
    let s1 = m.snapshot();
    assert!(s1.is_consistent());
    assert_eq!((s1.by_state[2], s1.grant), (3, Some(GrantLevel::Verified)));
    assert_ne!(s1.fingerprint().unwrap(), f0);
    assert_eq!(s1.journal_len, m.journal().len());

    let mut torn = s1;
    torn.regions = 4;
    assert!(!torn.is_consistent());
    let mut torn = s1;
    torn.by_state[0] = 1;
    assert!(!torn.is_consistent());
    let mut torn = s1;
    torn.grant = None;
    assert!(!torn.is_consistent());
    let mut torn = s1;
    torn.unread_critical = torn.journal_len + 1;
    assert!(!torn.is_consistent());
}

// ------------------------------------------------------------------- audit

#[test]
fn invariant_audit_catches_corruption() {
    let (m0, _mem) = trusted(Mode::Enforce);
    assert_eq!(check(&m0), Ok(()));

    let (mut m, _) = trusted(Mode::Enforce);
    m.baselines = super::baseline::BaselineStore::new();
    assert_eq!(check(&m), Err(Invariant::TrustedWithoutBaseline));

    let (mut m, _) = trusted(Mode::Enforce);
    m.trust[0].state = T::Unregistered;
    assert_eq!(check(&m), Err(Invariant::RegistryTrustMismatch));

    let mut m = dormant(Mode::Enforce);
    m.trust[0].state = T::Trusted;
    assert_eq!(check(&m), Err(Invariant::TrustedWhileDormant));
    m.trust[0].state = T::Compromised;
    assert_eq!(check(&m), Err(Invariant::DormantStateAdvanced));

    let (mut m, _) = trusted(Mode::Enforce);
    m.grant = None;
    assert_eq!(check(&m), Err(Invariant::GrantPhaseMismatch));

    let (mut m, _) = trusted(Mode::Enforce);
    m.trust[5].state = T::Pending;
    assert_eq!(check(&m), Err(Invariant::RegistryTrustMismatch));

    let (mut m, _) = trusted(Mode::Enforce);
    m.trust[0].state = T::Compromised;
    let old = *m.baseline_of(rid(1)).unwrap().current();
    m.baselines
        .stage(
            0,
            &UpdateTicket {
                id: rid(1),
                expected_current: old,
                next: Digest256([1; 32]),
            },
        )
        .unwrap();
    assert_eq!(check(&m), Err(Invariant::CompromisedWithPendingUpdate));

    let (mut m, _) = trusted(Mode::Enforce);
    m.grant = Some(restricted_grant());
    assert_eq!(check(&m), Err(Invariant::TrustedUnderRestrictedGrant));

    let (mut m, _) = trusted(Mode::Enforce);
    m.journal.set_next_seq_for_test(1);
    assert_eq!(check(&m), Err(Invariant::JournalOrder));
}

// ------------------------------------------------------- production hygiene

const PRODUCTION_SOURCES: [(&str, &str); 20] = [
    ("audit.rs", include_str!("audit.rs")),
    ("baseline.rs", include_str!("baseline.rs")),
    ("boundary.rs", include_str!("boundary.rs")),
    ("enforcement.rs", include_str!("enforcement.rs")),
    ("error.rs", include_str!("error.rs")),
    ("event.rs", include_str!("event.rs")),
    ("handoff.rs", include_str!("handoff.rs")),
    ("hash.rs", include_str!("hash.rs")),
    ("journal.rs", include_str!("journal.rs")),
    ("measurement.rs", include_str!("measurement.rs")),
    ("mod.rs", include_str!("mod.rs")),
    ("monitor.rs", include_str!("monitor.rs")),
    ("permissions.rs", include_str!("permissions.rs")),
    ("policy.rs", include_str!("policy.rs")),
    ("region.rs", include_str!("region.rs")),
    ("registry.rs", include_str!("registry.rs")),
    ("snapshot.rs", include_str!("snapshot.rs")),
    ("transitions.rs", include_str!("transitions.rs")),
    ("trust_state.rs", include_str!("trust_state.rs")),
    ("types.rs", include_str!("types.rs")),
];

#[test]
fn production_sources_have_no_forbidden_constructs() {
    let banned = [
        "unsafe",
        "unwrap(",
        "expect(",
        "panic!",
        concat!("to", "do!"),
        "unimplemented!",
        "extern crate",
        "Vec<",
        "Box<",
        "alloc::",
    ];
    for (name, src) in PRODUCTION_SOURCES {
        for pat in banned {
            let hit = src
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .any(|l| l.contains(pat));
            assert!(!hit, "{name} contains `{pat}`");
        }
    }
}

#[test]
fn host_adapter_and_tests_are_not_production_code() {
    let m = include_str!("mod.rs");
    assert!(m.contains("#[cfg(test)]\nmod host_adapter;"));
    assert!(m.contains("#[cfg(test)]\nmod tests;"));
    assert!(
        !PRODUCTION_SOURCES
            .iter()
            .any(|(n, _)| *n == "host_adapter.rs" || *n == "tests.rs")
    );
}

#[test]
fn error_codes_are_unique_and_stable() {
    let all = [
        E::InvalidRegionId,
        E::InvalidBoundary,
        E::BoundaryOverflow,
        E::Misaligned,
        E::RegionTooLarge,
        E::InvalidPermissions,
        E::WritableExecutable,
        E::PermissionKindMismatch,
        E::DuplicateRegion,
        E::OverlappingRegion,
        E::RegistryFull,
        E::RegistrySealed,
        E::RegionNotFound,
        E::NotActivated,
        E::AlreadyActivated,
        E::IllegalTransition,
        E::GenerationExhausted,
        E::RegionCompromised,
        E::RegionRevoked,
        E::NoBaseline,
        E::BaselineExists,
        E::BaselineStale,
        E::UpdateNotPermitted,
        E::UpdateNotPending,
        E::MeasurementUnavailable,
        E::MeasurementFailed,
        E::TrustCeiling,
        E::PolicyChangeDenied,
        E::JournalFull,
        E::JournalSequenceExhausted,
        E::HandoffA1NotVerified,
        E::HandoffEvidenceMissing,
        E::HandoffChainBroken,
        E::HandoffRestrictedNotAllowed,
        E::InvariantViolated,
        E::RegionNotReady,
    ];
    for (i, e) in all.iter().enumerate() {
        assert_eq!(usize::from(e.code()), i + 1);
    }
}
