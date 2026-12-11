//! I1 host tests. Every test drives the production I1 code together with the production G1
//! decoder (`pci::decode_bar`), G2 decoder/registry and G3 policy; nothing is re-implemented.
use super::address_range::{CheckedRange, checked_align_up};
use super::error::I1Error;
use super::HARDWARE_ACTIVATION_PERMITTED;
use super::audit::{FindingKind, MAX_FINDINGS, audit};
use super::bar_decoder::{
    RawBar, cross_check_with_g1, decode_bar_set, decode_raw_bar, unsized_bars,
};
use super::device::DeviceTable;
use super::generation::{Generation, SlotGeneration};
use super::ownership::{NoRamGuard, SliceRamGuard};
use super::pci_adapter::PciAdapter;
use super::recovery::recover_pending;
use super::registry::ResourceRegistry;
use super::release::{NullSink, ReleaseSink, release};
use super::reservation::{ReservationRequest, conflicts};
use super::resource::ResourceDescriptor;
use super::resource_kind::ResourceKind;
use super::resource_table::OwnerIndex;
use super::types::{HolderId, MAX_RESERVATIONS_PER_DEVICE, ReservationState, ResourceId, Sharing};
use crate::e2::device_id::{BusKind, DeviceId};
use crate::g2::resource::AddressSpace;
use crate::g3::policy::{Operation, authorize, bus_master_permitted, device_start_permitted};
use crate::pci::{PciFunction, decode_bar};

fn dev(n: u32) -> DeviceId {
    DeviceId::new(BusKind::Pci, 0, n, 1).unwrap()
}
fn holder(n: u32) -> HolderId {
    HolderId::new(n).unwrap()
}
fn mmio(owner: DeviceId, start: u64, len: u64) -> ResourceDescriptor {
    ResourceDescriptor::new(owner, ResourceKind::Mmio32, start, len, false, None, 0x10).unwrap()
}
fn req(d: ResourceDescriptor, h: u32) -> ReservationRequest {
    ReservationRequest {
        descriptor: d,
        holder: holder(h),
        sharing: Sharing::Exclusive,
    }
}

// Raw sizing data used across tests.
const MEM32: RawBar = RawBar {
    index: 0,
    low: 0xFE00_0000,
    high: None,
    mask_low: 0xFFFF_F000,
    mask_high: None,
};
const IO: RawBar = RawBar {
    index: 2,
    low: 0xC001,
    high: None,
    mask_low: 0xFFFF_FFE1,
    mask_high: None,
};
const MEM64: RawBar = RawBar {
    index: 3,
    low: 0x0010_000C,
    high: Some(1),
    mask_low: 0xFFF0_0000,
    mask_high: Some(0xFFFF_FFFF),
};

fn function_for(raws: &[RawBar]) -> PciFunction {
    let mut bars = [None; 6];
    for r in raws {
        bars[usize::from(r.index)] = decode_bar(r.low, r.high).unwrap();
    }
    PciFunction {
        raw: crate::hal_pci::PciDevice {
            bus: 0,
            dev: 3,
            func: 0,
            vendor: 0x1234,
            device: 0x5678,
            kind: crate::hal_pci::DeviceKind::Other,
            header: 0,
        },
        class_code: 2,
        subclass: 0,
        programming_interface: 0,
        revision_id: 1,
        parent: None,
        bars,
    }
}

// ---- A: descriptors, ranges ----
#[test]
fn valid_descriptor_is_accepted() {
    let d = mmio(dev(1), 0xFE00_0000, 0x1000);
    assert_eq!(d.range().len(), 0x1000);
    assert!(d.revalidate().is_ok());
}
#[test]
fn zero_length_is_rejected() {
    assert_eq!(
        ResourceDescriptor::new(dev(1), ResourceKind::Mmio32, 0x1000, 0, false, None, 0x10),
        Err(I1Error::ZeroLength)
    );
}
#[test]
fn range_overflow_is_rejected() {
    assert_eq!(
        CheckedRange::new(AddressSpace::Mmio, u64::MAX - 4, 16),
        Err(I1Error::Overflow)
    );
    assert_eq!(checked_align_up(u64::MAX, 0x1000), Err(I1Error::Overflow));
    let r = CheckedRange::new(AddressSpace::Mmio, 0x1000, 0x1000).unwrap();
    assert_eq!(r.sub_range(u64::MAX, 1), Err(I1Error::Overflow));
    assert_eq!(r.sub_range(0x800, 0x1000), Err(I1Error::OutOfRange));
    assert_eq!(r.sub_range(0x800, 0), Err(I1Error::ZeroLength));
    assert_eq!(r.sub_range(0x800, 0x100).unwrap().start(), 0x1800);
}
#[test]
fn alignment_failures_are_rejected() {
    assert_eq!(
        ResourceDescriptor::new(
            dev(1),
            ResourceKind::Mmio32,
            0x1008,
            0x1000,
            false,
            None,
            0x1000
        ),
        Err(I1Error::Misaligned)
    );
    assert_eq!(
        ResourceDescriptor::new(dev(1), ResourceKind::Mmio32, 0x1000, 0x1000, false, None, 3),
        Err(I1Error::BadAlignment)
    );
    assert_eq!(
        ResourceDescriptor::new(dev(1), ResourceKind::Mmio32, 0x1000, 0x1000, false, None, 0),
        Err(I1Error::BadAlignment)
    );
    // BAR-backed descriptors must have power-of-two size.
    assert_eq!(
        ResourceDescriptor::new(
            dev(1),
            ResourceKind::Mmio32,
            0x1000,
            0x3000,
            false,
            Some(0),
            0x1000
        ),
        Err(I1Error::BadSize)
    );
}
#[test]
fn kind_and_space_must_agree() {
    // I/O port range beyond 64 KiB, I/O kind with prefetch, 32-bit MMIO above 4 GiB.
    assert_eq!(
        ResourceDescriptor::new(dev(1), ResourceKind::IoPort, 0xFFF0, 0x20, false, None, 4),
        Err(I1Error::InvalidPortRange)
    );
    assert_eq!(
        ResourceDescriptor::new(dev(1), ResourceKind::IoPort, 0xC000, 0x20, true, None, 4),
        Err(I1Error::KindMismatch)
    );
    assert_eq!(
        ResourceDescriptor::new(
            dev(1),
            ResourceKind::Mmio32,
            0xFFFF_F000,
            0x2000,
            false,
            None,
            0x1000
        ),
        Err(I1Error::OutOfRange)
    );
    assert_eq!(
        ResourceDescriptor::new(
            dev(1),
            ResourceKind::MmioBelow1M,
            0xFF000,
            0x2000,
            false,
            None,
            0x1000
        ),
        Err(I1Error::OutOfRange)
    );
    assert_eq!(
        ResourceDescriptor::new(
            dev(1),
            ResourceKind::ExpansionRom,
            0x1000,
            0x1000,
            false,
            Some(0),
            0x1000
        ),
        Err(I1Error::KindMismatch)
    );
    assert_eq!(
        ResourceDescriptor::new(
            dev(1),
            ResourceKind::Mmio32,
            0x1000,
            0x1000,
            false,
            Some(6),
            0x1000
        ),
        Err(I1Error::InvalidBarIndex)
    );
}
#[test]
fn generation_zero_device_cannot_exist() {
    // DeviceId rejects generation zero, so an invalid owner is unrepresentable.
    assert!(DeviceId::new(BusKind::Pci, 0, 1, 0).is_err());
}

// ---- B: BAR decoding ----
#[test]
fn decodes_32bit_io_and_64bit_bars() {
    let m = decode_raw_bar(&MEM32).unwrap().unwrap();
    assert_eq!(
        (m.kind(), m.size(), m.range().start(), m.slots()),
        (ResourceKind::Mmio32, 0x1000, 0xFE00_0000, 1)
    );
    let io = decode_raw_bar(&IO).unwrap().unwrap();
    assert_eq!(
        (io.kind(), io.size(), io.range().space()),
        (ResourceKind::IoPort, 0x20, AddressSpace::IoPort)
    );
    let w = decode_raw_bar(&MEM64).unwrap().unwrap();
    assert_eq!(
        (
            w.kind(),
            w.size(),
            w.range().start(),
            w.slots(),
            w.prefetchable()
        ),
        (ResourceKind::Mmio64, 0x10_0000, 0x1_0010_0000, 2, true)
    );
    let set = decode_bar_set(&[MEM32, IO, MEM64]).unwrap();
    assert_eq!(set.len(), 3);
}
#[test]
fn unimplemented_bar_decodes_to_none() {
    let r = RawBar {
        index: 1,
        low: 0,
        high: None,
        mask_low: 0,
        mask_high: None,
    };
    assert_eq!(decode_raw_bar(&r), Ok(None));
}
#[test]
fn malformed_and_unsupported_bars_are_rejected() {
    let bad = |low, high, ml, mh| {
        decode_raw_bar(&RawBar {
            index: 0,
            low,
            high,
            mask_low: ml,
            mask_high: mh,
        })
    };
    assert_eq!(
        bad(0xFE00_0006, None, 0xFFFF_F000, None),
        Err(I1Error::ReservedBarType)
    );
    assert_eq!(
        bad(0xC003, None, 0xFFFF_FFE1, None),
        Err(I1Error::ReservedBarType)
    );
    assert_eq!(
        bad(0xFE00_0004, None, 0xFFFF_F000, None),
        Err(I1Error::MissingUpperDword)
    );
    assert_eq!(
        bad(0xFE00_0000, Some(0), 0xFFFF_F000, None),
        Err(I1Error::UnexpectedUpperDword)
    );
    assert_eq!(bad(0xFE00_0000, None, 0, None), Err(I1Error::EmptyMask));
    assert_eq!(
        bad(0xFE00_0000, None, 0xFFFF_B000, None),
        Err(I1Error::NonPowerOfTwoSize)
    );
    assert_eq!(
        bad(0xFE00_1000, None, 0xFFFF_0000, None),
        Err(I1Error::MisalignedBase)
    );
    assert_eq!(
        bad(u32::MAX, None, 0xFFFF_F000, None),
        Err(I1Error::ReservedBarType)
    );
    assert_eq!(
        decode_raw_bar(&RawBar {
            index: 6,
            low: 0xFE00_0000,
            high: None,
            mask_low: 0xFFFF_F000,
            mask_high: None
        }),
        Err(I1Error::InvalidBarIndex)
    );
    // A 64-bit BAR in the last slot has no room for its upper dword.
    assert_eq!(
        decode_raw_bar(&RawBar {
            index: 5,
            low: 0x0010_0004,
            high: Some(0),
            mask_low: 0xFFF0_0000,
            mask_high: Some(u32::MAX)
        }),
        Err(I1Error::MissingUpperDword)
    );
}
#[test]
fn bar_set_rejects_slot_conflicts_and_overlaps() {
    // 64-bit BAR at index 3 consumes slot 4.
    let upper = RawBar { index: 4, ..MEM32 };
    assert_eq!(
        decode_bar_set(&[MEM64, upper]),
        Err(I1Error::BarSlotConflict)
    );
    assert_eq!(
        decode_bar_set(&[MEM32, MEM32]),
        Err(I1Error::BarSlotConflict)
    );
    let overlapping = RawBar { index: 1, ..MEM32 };
    assert_eq!(
        decode_bar_set(&[MEM32, overlapping]),
        Err(I1Error::BarOverlap)
    );
    assert_eq!(decode_bar_set(&[MEM32; 7]), Err(I1Error::InvalidBarIndex));
}
#[test]
fn g1_cross_check_accepts_matching_and_rejects_mismatch() {
    let raws = [MEM32, IO, MEM64];
    let f = function_for(&raws);
    let set = decode_bar_set(&raws).unwrap();
    assert_eq!(cross_check_with_g1(&f, &set), Ok(()));
    // G1 sees the 64-bit BAR but sizing data is missing for it.
    let partial = decode_bar_set(&[MEM32, IO]).unwrap();
    assert_eq!(cross_check_with_g1(&f, &partial), Err(I1Error::G1Mismatch));
    // Sizing data claims a BAR G1 never saw.
    let g1_small = function_for(&[MEM32]);
    assert_eq!(
        cross_check_with_g1(&g1_small, &set),
        Err(I1Error::G1Mismatch)
    );
    // Different base.
    let moved = RawBar {
        low: 0xFD00_0000,
        ..MEM32
    };
    let set2 = decode_bar_set(&[moved]).unwrap();
    assert_eq!(
        cross_check_with_g1(&g1_small, &set2),
        Err(I1Error::G1Mismatch)
    );
}
#[test]
fn g1_inventory_bars_are_unsized_and_not_reservable() {
    let f = function_for(&[MEM32, MEM64]);
    let u = unsized_bars(&f);
    assert_eq!(u[0].unwrap().kind, ResourceKind::Mmio32);
    assert_eq!(u[3].unwrap().kind, ResourceKind::Mmio64);
    assert!(u[4].is_none());
}

// ---- C: reservation ----
#[test]
fn non_overlapping_reservations_succeed() {
    let mut r = ResourceRegistry::<8>::new(1);
    let a = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 1), &NoRamGuard)
        .unwrap();
    let b = r
        .reserve(req(mmio(dev(2), 0x2000, 0x1000), 2), &NoRamGuard)
        .unwrap();
    assert_ne!(a.id(), b.id());
    assert_eq!(r.live(), 2);
    assert!(audit(&r, &NoRamGuard).is_clean());
}
#[test]
fn overlap_and_duplicate_are_rejected() {
    let mut r = ResourceRegistry::<8>::new(1);
    let _a = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 1), &NoRamGuard)
        .unwrap();
    assert_eq!(
        r.reserve(req(mmio(dev(2), 0x1800, 0x1000), 2), &NoRamGuard),
        Err(I1Error::Conflict)
    );
    assert_eq!(
        r.reserve(req(mmio(dev(1), 0x1000, 0x1000), 1), &NoRamGuard),
        Err(I1Error::Duplicate)
    );
    assert_eq!(
        r.reserve(req(mmio(dev(2), 0x1000, 0x10), 2), &NoRamGuard),
        Err(I1Error::Conflict)
    );
    assert_eq!(r.live(), 1);
    assert_eq!(r.stats().rejected_conflict, 3);
    // Adjacent ranges do not overlap (half-open).
    assert!(
        r.reserve(req(mmio(dev(2), 0x2000, 0x1000), 2), &NoRamGuard)
            .is_ok()
    );
}
#[test]
fn io_and_mmio_spaces_never_alias() {
    let mut r = ResourceRegistry::<4>::new(1);
    let io = ResourceDescriptor::new(dev(1), ResourceKind::IoPort, 0x1000, 0x20, false, None, 4)
        .unwrap();
    let m = mmio(dev(1), 0x1000, 0x20);
    assert!(r.reserve(req(io, 1), &NoRamGuard).is_ok());
    assert!(r.reserve(req(m, 1), &NoRamGuard).is_ok());
}
#[test]
fn sharing_is_limited_to_same_device_opt_in() {
    let mut r = ResourceRegistry::<8>::new(1);
    let bar = mmio(dev(1), 0x1000, 0x1000);
    let sub = ResourceDescriptor::new(
        dev(1),
        ResourceKind::Mmio32,
        0x1000,
        0x100,
        false,
        None,
        0x10,
    )
    .unwrap();
    let shared = |d, h| ReservationRequest {
        descriptor: d,
        holder: holder(h),
        sharing: Sharing::SameDevice,
    };
    assert!(r.reserve(shared(bar, 1), &NoRamGuard).is_ok());
    assert!(r.reserve(shared(sub, 2), &NoRamGuard).is_ok());
    // Different device cannot join a shared region.
    let other = mmio(dev(2), 0x1000, 0x100);
    assert_eq!(
        r.reserve(shared(other, 3), &NoRamGuard),
        Err(I1Error::Conflict)
    );
    // Exclusive cannot overlap a shared one, and vice versa.
    assert_eq!(
        r.reserve(req(mmio(dev(1), 0x1200, 0x100), 4), &NoRamGuard),
        Err(I1Error::Conflict)
    );
    assert!(conflicts(
        &bar,
        Sharing::SameDevice,
        &sub,
        Sharing::Exclusive
    ));
    assert!(!conflicts(
        &bar,
        Sharing::SameDevice,
        &sub,
        Sharing::SameDevice
    ));
    assert!(audit(&r, &NoRamGuard).is_clean());
}
#[test]
fn ram_overlap_is_rejected_for_mmio_only() {
    let ram = [(0x10_0000u64, 0x4000_0000u64)];
    let guard = SliceRamGuard::new(&ram);
    let mut r = ResourceRegistry::<4>::new(1);
    assert_eq!(
        r.reserve(req(mmio(dev(1), 0x2000_0000, 0x1000), 1), &guard),
        Err(I1Error::RamOverlap)
    );
    assert!(
        r.reserve(req(mmio(dev(1), 0xFE00_0000, 0x1000), 1), &guard)
            .is_ok()
    );
    let io = ResourceDescriptor::new(
        dev(1),
        ResourceKind::IoPort,
        0x20_0000 & 0xFFF0,
        0x20,
        false,
        None,
        4,
    )
    .unwrap();
    assert!(r.reserve(req(io, 1), &guard).is_ok());
    assert_eq!(r.stats().rejected_ram_overlap, 1);
}
#[test]
fn table_exhaustion_is_safe() {
    let mut r = ResourceRegistry::<2>::new(1);
    let _a = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 1), &NoRamGuard)
        .unwrap();
    let _b = r
        .reserve(req(mmio(dev(2), 0x2000, 0x1000), 1), &NoRamGuard)
        .unwrap();
    assert_eq!(
        r.reserve(req(mmio(dev(3), 0x3000, 0x1000), 1), &NoRamGuard),
        Err(I1Error::TableFull)
    );
    assert_eq!(r.live(), 2);
    assert_eq!(r.stats().rejected_exhausted, 1);
    assert!(audit(&r, &NoRamGuard).is_clean());
}
#[test]
fn per_device_quota_is_enforced() {
    let mut r = ResourceRegistry::<32>::new(1);
    for i in 0..MAX_RESERVATIONS_PER_DEVICE {
        r.reserve(
            req(mmio(dev(1), 0x1000 * (u64::from(i) + 1), 0x1000), 1),
            &NoRamGuard,
        )
        .unwrap();
    }
    assert_eq!(
        r.reserve(req(mmio(dev(1), 0x100_0000, 0x1000), 1), &NoRamGuard),
        Err(I1Error::QuotaExceeded)
    );
    assert!(
        r.reserve(req(mmio(dev(2), 0x100_0000, 0x1000), 1), &NoRamGuard)
            .is_ok()
    );
    let mut idx = OwnerIndex::<2>::new();
    idx.increment(dev(1)).unwrap();
    idx.increment(dev(2)).unwrap();
    assert_eq!(idx.increment(dev(3)), Err(I1Error::TableFull));
    assert_eq!(idx.decrement(dev(9)), Err(I1Error::InvalidState));
}
#[test]
fn g3_policy_is_preserved_and_reservation_grants_no_hardware_access() {
    assert!(authorize(Operation::ReserveResource).is_ok());
    for op in [
        Operation::WriteConfig,
        Operation::EnableBusMaster,
        Operation::MapMmio,
        Operation::PortIo,
        Operation::ProgramMsi,
        Operation::StartDriver,
        Operation::SubmitDma,
    ] {
        assert!(authorize(op).is_err());
    }
    assert!(!bus_master_permitted() && !device_start_permitted() && !HARDWARE_ACTIVATION_PERMITTED);
    // Reserving does not change any of that.
    let mut r = ResourceRegistry::<2>::new(1);
    r.reserve(req(mmio(dev(1), 0x1000, 0x1000), 1), &NoRamGuard)
        .unwrap();
    assert!(authorize(Operation::MapMmio).is_err() && authorize(Operation::PortIo).is_err());
}

// ---- E: release ----
#[test]
fn release_succeeds_and_makes_handle_stale() {
    let mut r = ResourceRegistry::<4>::new(1);
    let h = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    assert_eq!(release(&mut r, &mut NullSink, &h, holder(7)), Ok(()));
    assert_eq!(r.live(), 0);
    assert_eq!(r.reservations_of(dev(1)), 0);
    assert_eq!(r.record(&h).err(), Some(I1Error::StaleHandle));
    // The range is free again and the slot is reused with a newer generation.
    let h2 = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    assert_eq!(h2.id().slot(), h.id().slot());
    assert!(h2.id().generation() > h.id().generation());
    assert_eq!(r.record(&h).err(), Some(I1Error::StaleHandle));
}
#[test]
fn repeated_release_is_deterministic() {
    let mut r = ResourceRegistry::<4>::new(1);
    let h = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    release(&mut r, &mut NullSink, &h, holder(7)).unwrap();
    for _ in 0..3 {
        assert_eq!(
            release(&mut r, &mut NullSink, &h, holder(7)),
            Err(I1Error::StaleHandle)
        );
    }
    assert_eq!(r.stats().release_ok, 1);
    assert_eq!(r.live(), 0);
}
#[test]
fn unauthorized_release_changes_nothing() {
    let mut r = ResourceRegistry::<4>::new(1);
    let h = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    assert_eq!(
        release(&mut r, &mut NullSink, &h, holder(8)),
        Err(I1Error::WrongCaller)
    );
    assert_eq!(r.live(), 1);
    assert_eq!(r.record(&h).unwrap().state(), ReservationState::Active);
    assert_eq!(r.stats().release_rejected, 1);
    assert_eq!(release(&mut r, &mut NullSink, &h, holder(7)), Ok(()));
}
#[test]
fn handle_from_another_registry_is_rejected() {
    let mut a = ResourceRegistry::<4>::new(1);
    let mut b = ResourceRegistry::<4>::new(2);
    let ha = a
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    let _hb = b
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    assert_eq!(
        release(&mut b, &mut NullSink, &ha, holder(7)),
        Err(I1Error::ForeignHandle)
    );
    assert_eq!(b.live(), 1);
}

struct FailingSink {
    failures_left: u32,
    calls: u32,
}
impl ReleaseSink for FailingSink {
    fn release_external(
        &mut self,
        _: ResourceId,
        _: &ResourceDescriptor,
        _: Sharing,
    ) -> Result<(), I1Error> {
        self.calls += 1;
        if self.failures_left > 0 {
            self.failures_left -= 1;
            Err(I1Error::MirrorFailure)
        } else {
            Ok(())
        }
    }
}
#[test]
fn partial_release_failure_preserves_ownership_and_can_retry() {
    let mut r = ResourceRegistry::<4>::new(1);
    let h = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    let mut sink = FailingSink {
        failures_left: 1,
        calls: 0,
    };
    assert_eq!(
        release(&mut r, &mut sink, &h, holder(7)),
        Err(I1Error::MirrorFailure)
    );
    // Record retained, still blocks conflicting reservations, visible to the audit.
    assert_eq!(r.live(), 1);
    assert_eq!(
        r.record(&h).unwrap().state(),
        ReservationState::ReleasePending
    );
    assert_eq!(
        r.reserve(req(mmio(dev(2), 0x1000, 0x1000), 2), &NoRamGuard),
        Err(I1Error::Conflict)
    );
    let rep = audit(&r, &NoRamGuard);
    assert!(rep.has(FindingKind::PendingRelease) && !rep.has_corruption());
    assert_eq!(r.stats().release_partial_failures, 1);
    // Wrong caller still cannot touch a pending release.
    assert_eq!(
        release(&mut r, &mut sink, &h, holder(9)),
        Err(I1Error::WrongCaller)
    );
    // Retry with the same handle succeeds.
    assert_eq!(release(&mut r, &mut sink, &h, holder(7)), Ok(()));
    assert_eq!(r.live(), 0);
    assert!(audit(&r, &NoRamGuard).is_clean());
}
#[test]
fn pending_releases_are_recovered() {
    let mut r = ResourceRegistry::<4>::new(1);
    let h1 = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    let h2 = r
        .reserve(req(mmio(dev(2), 0x2000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    let _ = (
        release(
            &mut r,
            &mut FailingSink {
                failures_left: 9,
                calls: 0,
            },
            &h1,
            holder(7),
        ),
        release(
            &mut r,
            &mut FailingSink {
                failures_left: 9,
                calls: 0,
            },
            &h2,
            holder(7),
        ),
    );
    assert_eq!(r.pending_count(), 2);
    // Recovery with a still-failing sink completes nothing and loses nothing.
    let rep = recover_pending(
        &mut r,
        &mut FailingSink {
            failures_left: 9,
            calls: 0,
        },
    );
    assert_eq!((rep.attempted, rep.completed, rep.still_pending), (2, 0, 2));
    assert_eq!(r.live(), 2);
    let rep = recover_pending(&mut r, &mut NullSink);
    assert_eq!((rep.attempted, rep.completed, rep.still_pending), (2, 2, 0));
    assert_eq!(
        (r.live(), r.pending_count(), r.stats().recovered),
        (0, 0, 2)
    );
    assert_eq!(r.record(&h1).err(), Some(I1Error::StaleHandle));
    assert!(audit(&r, &NoRamGuard).is_clean());
}

// ---- generations ----
#[test]
fn generation_overflow_retires_slot_without_wrapping() {
    assert!(Generation::LAST.next().is_none());
    assert!(Generation::new(0).is_none());
    let mut g = SlotGeneration::starting_at(Generation::LAST);
    assert_eq!(g.advance(), Err(I1Error::GenerationExhausted));
    assert!(g.is_retired() && !g.matches(Generation::LAST));
    assert_eq!(g.advance(), Err(I1Error::GenerationExhausted));

    let mut r = ResourceRegistry::<2>::with_generation_floor(1, Generation::LAST);
    let h = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    assert_eq!(release(&mut r, &mut NullSink, &h, holder(7)), Ok(()));
    assert_eq!(r.retired_count(), 1);
    assert_eq!(r.stats().retired_slots, 1);
    assert_eq!(r.record(&h).err(), Some(I1Error::StaleHandle));
    // Retired slot is never reused; the other slot still works, then the table is full.
    let h2 = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard)
        .unwrap();
    assert_ne!(h2.id().slot(), h.id().slot());
    release(&mut r, &mut NullSink, &h2, holder(7)).unwrap();
    assert_eq!(
        r.reserve(req(mmio(dev(1), 0x1000, 0x1000), 7), &NoRamGuard),
        Err(I1Error::TableFull)
    );
    assert!(audit(&r, &NoRamGuard).is_clean());
}

// ---- F: audit ----
#[test]
fn audit_detects_corruption() {
    let mk = || {
        let mut r = ResourceRegistry::<4>::new(1);
        let a = r
            .reserve(req(mmio(dev(1), 0x1000, 0x1000), 1), &NoRamGuard)
            .unwrap();
        let b = r
            .reserve(req(mmio(dev(2), 0x2000, 0x1000), 1), &NoRamGuard)
            .unwrap();
        (r, a, b)
    };
    // Exclusive overlap injected behind the registry's back.
    let (mut r, a, _b) = mk();
    let mut rec = r.test_slot_mut(usize::from(a.id().slot())).record.unwrap();
    rec.descriptor = mmio(dev(2), 0x1800, 0x1000);
    r.test_slot_mut(usize::from(a.id().slot())).record = Some(rec);
    let rep = audit(&r, &NoRamGuard);
    assert!(rep.has(FindingKind::ExclusiveOverlap) && rep.has(FindingKind::OwnerIndexMismatch));
    // Duplicate record.
    let (mut r, a, b) = mk();
    let mut rec = r.test_slot_mut(usize::from(b.id().slot())).record.unwrap();
    rec.descriptor = *r.record(&a).unwrap().descriptor();
    r.test_slot_mut(usize::from(b.id().slot())).record = Some(rec);
    assert!(audit(&r, &NoRamGuard).has(FindingKind::DuplicateRecord));
    // Stale generation inside a record.
    let (mut r, a, _b) = mk();
    r.test_slot_mut(usize::from(a.id().slot())).generation =
        SlotGeneration::starting_at(Generation::new(5).unwrap());
    assert!(audit(&r, &NoRamGuard).has(FindingKind::GenerationMismatch));
    // Live count drift.
    let (mut r, _a, _b) = mk();
    *r.test_live_mut() = 7;
    assert!(audit(&r, &NoRamGuard).has(FindingKind::LiveCountMismatch));
    // Owner-index drift.
    let (mut r, _a, _b) = mk();
    r.test_owners_mut().increment(dev(1)).unwrap();
    assert!(audit(&r, &NoRamGuard).has(FindingKind::OwnerIndexMismatch));
    // RAM overlap discovered after the fact.
    let (r, _a, _b) = mk();
    let ram = [(0x1000u64, 0x1800u64)];
    assert!(audit(&r, &SliceRamGuard::new(&ram)).has(FindingKind::RamOverlap));
}
#[test]
fn audit_findings_are_bounded() {
    let mut r = ResourceRegistry::<32>::new(1);
    for i in 0..30u64 {
        r.reserve(
            req(mmio(dev(1 + (i / 10) as u32), 0x1000 * (i + 1), 0x1000), 1),
            &NoRamGuard,
        )
        .unwrap();
    }
    let ram = [(0u64, u64::MAX / 2)];
    let rep = audit(&r, &SliceRamGuard::new(&ram));
    assert!(rep.total as usize > MAX_FINDINGS);
    assert_eq!(rep.findings().count(), MAX_FINDINGS);
    assert!(rep.truncated() && rep.has_corruption());
}
#[test]
fn snapshot_reports_bounded_statistics() {
    let mut r = ResourceRegistry::<4>::new(1);
    let h = r
        .reserve(req(mmio(dev(1), 0x1000, 0x1000), 1), &NoRamGuard)
        .unwrap();
    let _ = r.reserve(req(mmio(dev(1), 0x1000, 0x1000), 1), &NoRamGuard);
    let s = r.snapshot();
    assert_eq!(
        (s.capacity, s.live, s.pending_release, s.devices),
        (4, 1, 0, 1)
    );
    assert_eq!(
        (
            s.stats.reserve_attempts,
            s.stats.reserve_ok,
            s.stats.high_water
        ),
        (2, 1, 1)
    );
    release(&mut r, &mut NullSink, &h, holder(1)).unwrap();
    assert_eq!(r.snapshot().stats.release_ok, 1);
}

// ---- device table ----
#[test]
fn device_table_rules() {
    let mut t = DeviceTable::<1>::new();
    let set = decode_bar_set(&[MEM32]).unwrap();
    assert_eq!(t.register(dev(1), set), Ok(()));
    assert_eq!(t.register(dev(1), set), Err(I1Error::DeviceExists));
    assert_eq!(t.register(dev(2), set), Err(I1Error::TableFull));
    assert_eq!(t.unregister(dev(1), 1), Err(I1Error::DeviceInUse));
    assert_eq!(t.unregister(dev(9), 0), Err(I1Error::DeviceUnknown));
    assert_eq!(t.unregister(dev(1), 0), Ok(()));
    assert!(t.is_empty());
}

// ---- G1/G2 integrated adapter ----
fn adapter_with(raws: &[RawBar], d: DeviceId) -> PciAdapter<8, 8> {
    let mut a = PciAdapter::<8, 8>::new(1);
    a.register_function(&function_for(raws), d, raws).unwrap();
    a
}
#[test]
fn adapter_reserves_and_releases_all_bars_through_g1_g2() {
    let raws = [MEM32, IO, MEM64];
    let d = dev(0x0300);
    let mut a = adapter_with(&raws, d);
    let mut res = a.reserve_bars(d, holder(5), &NoRamGuard).unwrap();
    assert_eq!(a.registry.live(), 3);
    assert_eq!(
        a.mirror.lease_count(),
        3,
        "G2 manager mirrors every exclusive reservation"
    );
    assert!(res.handles[0].is_some() && res.handles[2].is_some() && res.handles[3].is_some());
    assert!(audit(&a.registry, &NoRamGuard).is_clean());
    // Second reservation of the same device is a duplicate; nothing leaks.
    assert!(a.reserve_bars(d, holder(5), &NoRamGuard).is_err());
    assert_eq!((a.registry.live(), a.mirror.lease_count()), (3, 3));
    // Wrong caller cannot release; state unchanged.
    assert_eq!(
        a.release_bars(&mut res, holder(6)),
        Err(I1Error::WrongCaller)
    );
    assert_eq!(a.registry.live(), 3);
    assert_eq!(a.release_bars(&mut res, holder(5)), Ok(()));
    assert_eq!((a.registry.live(), a.mirror.lease_count()), (0, 0));
    assert!(res.handles.iter().all(Option::is_none));
}
#[test]
fn adapter_rolls_back_when_a_later_bar_conflicts() {
    let raws = [MEM32, IO];
    let d = dev(0x0300);
    let mut a = adapter_with(&raws, d);
    // Another device already owns the I/O window, so the second BAR fails.
    let io = ResourceDescriptor::new(
        dev(0x0400),
        ResourceKind::IoPort,
        0xC000,
        0x20,
        false,
        None,
        4,
    )
    .unwrap();
    let _other = a.registry.reserve(req(io, 9), &NoRamGuard).unwrap();
    assert_eq!(
        a.reserve_bars(d, holder(5), &NoRamGuard).err(),
        Some(I1Error::Conflict)
    );
    assert_eq!(a.registry.live(), 1);
    assert_eq!(a.registry.reservations_of(d), 0);
    assert_eq!(a.registry.pending_count(), 0);
    assert_eq!(a.mirror.lease_count(), 0);
}
#[test]
fn adapter_rejects_function_with_mismatched_sizing_data() {
    let mut a = PciAdapter::<8, 8>::new(1);
    let f = function_for(&[MEM32, IO]);
    assert_eq!(
        a.register_function(&f, dev(1), &[MEM32]),
        Err(I1Error::G1Mismatch)
    );
    assert_eq!(
        a.reserve_bars(dev(1), holder(1), &NoRamGuard).err(),
        Some(I1Error::DeviceUnknown)
    );
}
#[test]
fn adapter_policy_and_ram_guard_apply() {
    let d = dev(0x0300);
    let mut a = adapter_with(&[MEM32], d);
    let ram = [(0xFE00_0000u64, 0xFE00_1000u64)];
    assert_eq!(
        a.reserve_bars(d, holder(1), &SliceRamGuard::new(&ram))
            .err(),
        Some(I1Error::RamOverlap)
    );
    assert_eq!(a.registry.live(), 0);
}
#[test]
fn default_boot_path_is_untouched() {
    // I1 is only reachable through cfg(euk_i1); kernel.rs must not call into it. The static
    // audit (audit_i1.py) enforces this textually; here we assert the dormant constants.
    assert!(!HARDWARE_ACTIVATION_PERMITTED);
}
