//! F4 integration tests. These run the real F4 modules over the real F3 VM, with F3's
//! mock frame source/backend for fast logic tests and with the real physical frame
//! allocator, the real mapped-window backend and F3's fault-injection wrappers for the
//! fault sweep. Everything here is host-model evidence only: no CR3 load, no QEMU.
extern crate std;

// Compile the opt-in activation policies in the host harness as well as in the
// freestanding runtime build. These modules contain no hardware CR3 implementation.
#[path = "../runtime/address_space_activation.rs"]
mod runtime_single_cpu_activation;
#[path = "../runtime/smp_activation.rs"]
mod runtime_per_cpu_activation;

use super::{
    AddressSpace, E4Error, VaRange,
    activation::{ActivationError, ActivationManager, test_support::HostLoader},
    fault::{FatalFault, FatalReason, FaultReporter, FaultResolution},
    fault_context::FaultContext,
    guard::GuardSide,
    identity::{HandleError, InsertError, SpaceHandle, SpaceTable},
    mapping::NewRegion,
    permissions::Protection,
    region::{Backing, RegionError, RegionKind},
    region_policy::{PolicyError, RegionPolicy},
    scrub::{FrameScrubber, ScrubError},
    table_allocator::{QuotaError, TableQuota},
    table_walk,
    tlb::test_support::RecordingTlb,
};
use crate::e3::vm::{
    backend::MockBackend,
    frame_source::MockFrames,
    space::{VmConfig, VmError, VmHealth},
};
use std::vec::Vec;

const CFG: VmConfig = VmConfig::new(true, 52);
const LIMIT: u64 = 1 << 36;
const MIB2: u64 = 2 * 1024 * 1024;

/// Zero scrubber that remembers what it was asked to clear.
#[derive(Default)]
struct RecScrub {
    cleared: Vec<u64>,
    fail: bool,
}
impl FrameScrubber for RecScrub {
    fn scrub(
        &mut self,
        lease: crate::e3::vm::frame_source::FrameLease,
    ) -> Result<(), ScrubError> {
        if self.fail {
            return Err(ScrubError);
        }
        self.cleared.push(lease.physical());
        Ok(())
    }
}

type Space = AddressSpace<MockFrames<48>, MockBackend<48>, RecordingTlb, RecScrub, 48, 128, 32>;
type Table = SpaceTable<Space, 4>;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap()
}

fn policy() -> RegionPolicy {
    RegionPolicy::user(true, LIMIT)
}

fn build(
    base: u64,
    policy: RegionPolicy,
    quota: usize,
) -> impl FnOnce(SpaceHandle) -> Result<Space, E4Error> {
    move |h| {
        Space::create(
            h,
            MockFrames::new(base),
            MockBackend::new(),
            RecordingTlb::default(),
            RecScrub::default(),
            CFG,
            policy,
            TableQuota::new(quota),
            0,
        )
        .map_err(|f| f.error)
    }
}

fn new_table() -> Box<Table> {
    Box::new(SpaceTable::new())
}

fn add(table: &mut Table, base: u64) -> SpaceHandle {
    table.insert_with(build(base, policy(), 40)).unwrap()
}

fn rng(start: u64, pages: u64) -> VaRange {
    VaRange::new(start, pages * 4096).unwrap()
}

fn data(start: u64, pages: u64, prot: Protection) -> NewRegion {
    NewRegion::new(
        rng(start, pages),
        prot,
        RegionKind::Data,
        Backing::Anonymous,
    )
}

fn fault(address: u64, code: u64) -> FaultContext {
    FaultContext {
        address,
        error_code: code,
        instruction_pointer: 0x40_0000,
        from_user: true,
        cpu: 0,
    }
}

fn assert_sound(s: &Space) {
    s.verify().unwrap();
    assert_eq!(s.vm().health(), VmHealth::Healthy);
    assert!(!s.is_degraded());
}

#[derive(Default)]
struct Reports(Vec<FatalFault>);
impl FaultReporter for Reports {
    fn report(&mut self, f: &FatalFault) {
        self.0.push(*f);
    }
}

// ---------------------------------------------------------------- lifecycle

#[test]
fn lifecycle_stale_handles_and_isolation() {
    big(|| {
        let mut t = new_table();
        let a = add(&mut t, 0x10_0000);
        let b = add(&mut t, 0x80_0000);
        assert!(t.roots_distinct());
        assert_ne!(
            t.get(a).unwrap().root_physical(),
            t.get(b).unwrap().root_physical()
        );
        t.get_mut(a)
            .unwrap()
            .map_region(data(0x10000, 4, Protection::RW))
            .unwrap();
        // The other space is untouched by it.
        assert_eq!(t.get(b).unwrap().vm().mapping_count(), 0);
        assert!(t.get(b).unwrap().regions().is_empty());

        let report = t.get_mut(a).unwrap().destroy().unwrap();
        assert_eq!(
            (
                report.pages_unmapped,
                report.frames_released,
                report.regions_dropped
            ),
            (4, 4, 1)
        );
        assert_eq!(t.get(a).unwrap().vm().mapping_count(), 0);
        let mut dead = t.remove(a).unwrap();
        assert_eq!(
            dead.vm_mut().frames_mut().live(),
            0,
            "every frame, tables included, was returned"
        );
        assert_eq!(t.get(a).err(), Some(HandleError::Stale));
        let c = add(&mut t, 0x100_0000);
        assert_eq!(c.slot(), a.slot());
        assert_eq!(
            t.get(a).err(),
            Some(HandleError::Stale),
            "reused slot, old handle still dead"
        );
        assert!(t.get(c).is_ok());
        assert!(
            matches!(dead.destroy(), Err(E4Error::Lifecycle(_))),
            "a destroyed space cannot be destroyed or used again"
        );
        assert_eq!(
            dead.map_region(data(0x10000, 1, Protection::RW))
                .err()
                .map(|e| matches!(e, E4Error::Lifecycle(_))),
            Some(true)
        );
    });
}

#[test]
fn creation_validates_its_configuration_and_hands_parts_back() {
    big(|| {
        let mk = |policy: RegionPolicy, quota: usize, cpu: u8| {
            let mut t = new_table();
            let r = t.insert_with(|h| {
                Space::create(
                    h,
                    MockFrames::new(0x10_0000),
                    MockBackend::new(),
                    RecordingTlb::default(),
                    RecScrub::default(),
                    CFG,
                    policy,
                    TableQuota::new(quota),
                    cpu,
                )
                .map_err(|f| f.error)
            });
            (r.err(), t.live())
        };
        assert_eq!(
            mk(RegionPolicy::user(false, LIMIT), 8, 0),
            (
                Some(InsertError::Build(E4Error::Config(
                    "policy and VM disagree about NX support"
                ))),
                0
            )
        );
        assert!(matches!(
            mk(policy(), 0, 0).0,
            Some(InsertError::Build(E4Error::Config(_)))
        ));
        assert!(
            matches!(
                mk(policy(), 49, 0).0,
                Some(InsertError::Build(E4Error::Config(_)))
            ),
            "quota above table capacity"
        );
        assert!(matches!(
            mk(policy(), 8, 9).0,
            Some(InsertError::Build(E4Error::Config(_)))
        ));
        assert!(matches!(
            mk(RegionPolicy::user(true, 1 << 60), 8, 0).0,
            Some(InsertError::Build(E4Error::Config(_)))
        ));
        // A VM that cannot be built returns its parts: here the very first frame fails.
        let mut frames = MockFrames::<48>::new(0x10_0000);
        frames.fail_allocations(0, 1);
        let failure = Space::create(
            crate::e4::identity::SpaceTable::<(), 1>::new()
                .insert_with::<()>(|h| Ok(h).map(|_| ()))
                .map(|_| ())
                .map_or_else(|_| unreachable!(), |_| fake_handle()),
            frames,
            MockBackend::new(),
            RecordingTlb::default(),
            RecScrub::default(),
            CFG,
            policy(),
            TableQuota::new(8),
            0,
        );
        match failure {
            Err(f) => {
                assert_eq!(f.error, E4Error::Vm(VmError::Frame));
                assert!(matches!(f.leftovers, super::Leftovers::Failed(_)));
            }
            Ok(_) => panic!("creation must fail"),
        }
    });
}

fn fake_handle() -> SpaceHandle {
    let mut t = SpaceTable::<(), 1>::new();
    t.insert_with::<()>(|_| Ok(())).unwrap();
    let h = t.handles().next().unwrap();
    h
}

// ------------------------------------------------------------------ regions

#[test]
fn anonymous_regions_are_scrubbed_before_mapping_and_owned_by_the_vm() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        s.map_region(data(0x10000, 3, Protection::RW)).unwrap();
        assert_eq!(s.vm().mapping_count(), 3);
        let cleared = s.scrubber().cleared.clone();
        assert_eq!(cleared.len(), 3, "one scrub per data frame");
        for va in [0x10000u64, 0x11000, 0x12000] {
            let tr = s.vm().translate(va).unwrap();
            assert!(
                cleared.contains(&tr.physical),
                "frame {:#x} was scrubbed before it was mapped",
                tr.physical
            );
            assert_eq!(Protection::from_perms(tr.permissions), Protection::RW);
            assert!(tr.permissions.user);
        }
        assert_sound(s);
        let r = s.reclaim().unwrap();
        assert_eq!(r.consistency.pages_mapped, 3);
        assert_eq!(r.consistency.tables, 4, "root + PDPT + PD + PT");
    });
}

#[test]
fn failed_scrub_quarantines_frame_until_retry_succeeds() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();

        s.scrubber_mut().fail = true;
        assert_eq!(
            s.map_region(data(0x10000, 2, Protection::RW)).err(),
            Some(E4Error::Scrub)
        );

        assert_eq!(s.vm().mapping_count(), 0);
        assert!(s.regions().is_empty());
        assert_eq!(
            s.vm().data_frames().count(),
            1,
            "the uncleared frame must remain owned"
        );
        assert_eq!(
            s.vm_mut().frames_mut().live(),
            2,
            "root table plus quarantined data frame"
        );
        assert!(s.is_degraded());

        // Once the scrubber recovers, the retained lease can be released.
        s.scrubber_mut().fail = false;
        assert_eq!(s.release_stranded().unwrap(), 1);
        assert_eq!(s.vm().data_frames().count(), 0);
        assert_eq!(s.vm_mut().frames_mut().live(), 1);

        s.reclaim().unwrap();
        assert!(!s.is_degraded());
        assert_sound(s);
    });
}

#[test]
fn overlap_alignment_overflow_and_canonical_errors() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        s.map_region(data(0x10000, 4, Protection::RW)).unwrap();
        assert_eq!(
            s.map_region(data(0x12000, 4, Protection::RW)).err(),
            Some(RegionError::Overlap.into())
        );
        assert_eq!(
            s.map_region(data(0xf000, 2, Protection::RW)).err(),
            Some(RegionError::Overlap.into())
        );
        assert!(
            s.map_region(data(0x14000, 1, Protection::RW)).is_ok(),
            "abutting is fine"
        );
        // Range construction errors never reach the space.
        assert!(VaRange::new(0x10001, 0x1000).is_err());
        assert!(VaRange::new(0x10000, 0x1001).is_err());
        assert!(VaRange::new(u64::MAX - 0xfff, 0x2000).is_err());
        assert!(VaRange::new(0x0000_7fff_ffff_f000, 0x2000).is_err());
        assert!(VaRange::new(0xffff_8000_0000_0000, u64::MAX).is_err());
        // Kernel-half region in a user space.
        let k = NewRegion::new(
            rng(0xffff_8000_0001_0000, 1),
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        );
        assert_eq!(
            s.map_region(k).err(),
            Some(PolicyError::HalfNotAllowed.into())
        );
        assert_eq!(s.vm().mapping_count(), 5, "refusals changed nothing");
        assert_sound(s);
    });
}

#[test]
fn w_xor_x_is_enforced_at_creation_and_on_protection_change() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        let wx = Protection {
            read: true,
            write: true,
            execute: true,
        };
        assert!(matches!(
            s.map_region(data(0x10000, 1, wx)).err(),
            Some(E4Error::Policy(PolicyError::Protection(_)))
        ));
        let code = NewRegion::new(
            rng(0x20000, 2),
            Protection::RX,
            RegionKind::Code,
            Backing::Anonymous,
        );
        s.map_region(code).unwrap();
        assert_eq!(
            s.protect_range(rng(0x20000, 2), Protection::RW).err(),
            Some(PolicyError::KindProtection.into()),
            "code never becomes writable"
        );
        s.map_region(data(0x30000, 1, Protection::RW)).unwrap();
        assert_eq!(
            s.protect_range(
                rng(0x30000, 1),
                Protection {
                    read: true,
                    write: true,
                    execute: true
                }
            )
            .err()
            .map(|e| matches!(e, E4Error::Policy(_))),
            Some(true)
        );
        assert_eq!(
            s.protect_range(rng(0x30000, 1), Protection::RX).err(),
            Some(PolicyError::KindProtection.into()),
            "data never becomes executable"
        );
        // Hardware view agrees: the executable page is not writable, data is NX.
        assert!(!s.vm().translate(0x20000).unwrap().permissions.write);
        assert!(!s.vm().translate(0x30000).unwrap().permissions.execute);
        assert_sound(s);
    });
}

#[test]
fn protect_splits_regions_updates_pages_and_merges_back() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        s.map_region(data(0x10000, 6, Protection::RW)).unwrap();
        let report = s.protect_range(rng(0x12000, 2), Protection::READ).unwrap();
        assert_eq!((report.pages_changed, report.regions_changed), (2, 1));
        assert_eq!(s.regions().len(), 3);
        for (va, expect) in [
            (0x11000u64, Protection::RW),
            (0x12000, Protection::READ),
            (0x13000, Protection::READ),
            (0x14000, Protection::RW),
        ] {
            assert_eq!(
                Protection::from_perms(s.vm().translate(va).unwrap().permissions),
                expect,
                "{va:#x}"
            );
        }
        assert_sound(s);
        s.protect_range(rng(0x12000, 2), Protection::RW).unwrap();
        assert_eq!(s.regions().len(), 1, "identical neighbours merged");
        assert_sound(s);
        assert_eq!(
            s.protect_range(rng(0x10000, 8), Protection::READ).err(),
            Some(RegionError::Gap.into())
        );
    });
}

#[test]
fn protect_is_all_or_nothing_when_an_invalidation_fails() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        s.map_region(data(0x10000, 4, Protection::RW)).unwrap();
        let before = s.vm().tlb().inner().calls;
        // Fail the third page's invalidation, once.
        s.vm_mut().tlb_mut().inner_mut().fail_once_at = Some(before + 2);
        assert_eq!(
            s.protect_range(rng(0x10000, 4), Protection::READ).err(),
            Some(E4Error::Vm(VmError::TlbUncertain))
        );
        for va in [0x10000u64, 0x11000, 0x12000, 0x13000] {
            assert_eq!(
                Protection::from_perms(s.vm().translate(va).unwrap().permissions),
                Protection::RW,
                "{va:#x} restored"
            );
        }
        assert_eq!(s.regions().iter().next().unwrap().prot, Protection::RW);
        assert!(!s.is_degraded());
        assert_sound(s);
        // And it works once the fault is gone.
        s.protect_range(rng(0x10000, 4), Protection::READ).unwrap();
        assert_sound(s);
    });
}

#[test]
fn guarded_stack_demand_paging_and_guard_faults() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        let (guard, stack) = s
            .map_guarded_stack(0x20_0000, 4, 2, Backing::Demand)
            .unwrap();
        assert_eq!(s.vm().mapping_count(), 0, "demand stack maps nothing yet");
        // The guard really blocks mapping: F3 refuses the reserved range.
        assert_eq!(
            s.map_region(data(0x1f_e000, 1, Protection::RW)).err(),
            Some(RegionError::Overlap.into())
        );
        let mut reports = Reports::default();
        // First touch of the top stack page fills a zeroed frame.
        let res = s
            .handle_fault_reporting(&fault(0x20_3ff8, 0b110), &mut reports)
            .unwrap();
        assert_eq!(res, FaultResolution::DemandFilled { page: 0x20_3000 });
        assert_eq!(s.vm().mapping_count(), 1);
        assert_eq!(s.scrubber().cleared.len(), 1);
        assert!(s.vm().translate(0x20_3000).unwrap().permissions.write);
        assert_sound(s);
        // Running off the bottom lands in the guard: fatal, identified as overflow.
        let err = s
            .handle_fault_reporting(&fault(0x1f_f000, 0b110), &mut reports)
            .unwrap_err();
        match err.reason {
            FatalReason::GuardPage(hit) => {
                assert_eq!(hit.side, GuardSide::BelowStack);
                assert_eq!((hit.guard, hit.stack), (guard, Some(stack)));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(err.region, Some(guard));
        assert_eq!(reports.0.len(), 1);
        assert_eq!(s.vm().mapping_count(), 1, "a fatal fault maps nothing");
        // Executing from the stack is a protection violation even though it is demand-backed.
        let nx = s.handle_fault(&fault(0x20_0000, 0b10100)).unwrap_err();
        assert_eq!(
            nx.reason,
            FatalReason::ProtectionViolation(super::permissions::Access::Execute)
        );
        // Unmapping the whole stack and then the guard releases the F3 reservation.
        s.unmap_region(0x20_0000).unwrap();
        s.unmap_region(0x1f_e000).unwrap();
        assert!(
            s.map_region(data(0x1f_e000, 2, Protection::RW)).is_ok(),
            "reservation was released"
        );
        assert_sound(s);
    });
}

#[test]
fn unmap_guard_succeeds_if_f3_reservation_was_already_released() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();

        s.map_guarded_stack(0x20_0000, 4, 2, Backing::Demand)
            .unwrap();

        // Simulate a previous cleanup attempt releasing F3's reservation.
        s.vm_mut().release_guard(0x1f_e000).unwrap();
        assert!(!s.vm().guard_reserved(0x1f_e000));

        // F4 must recognize that the reservation is already gone.
        s.unmap_region(0x1f_e000).unwrap();

        assert!(s.regions().get(0x1f_e000).is_none());
        assert_eq!(s.regions().len(), 1);
        assert_sound(s);
    });
}

#[test]
fn destroy_preserves_guard_region_when_f3_is_inactive() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();

        s.map_guarded_stack(0x20_0000, 4, 2, Backing::Demand)
            .unwrap();

        // Fault injection: F3 becomes inactive while its guard remains reserved.
        s.vm_mut().teardown().unwrap();

        assert!(matches!(
            s.destroy(),
            Err(E4Error::Vm(VmError::Inactive))
        ));

        // F4 must not discard metadata or report successful destruction.
        assert!(s.is_degraded());
        assert_eq!(
            s.lifecycle().state(),
            super::lifecycle::LifecycleState::Draining
        );
        assert_eq!(s.regions().len(), 2);
        assert!(s.regions().get(0x1f_e000).is_some());
        assert!(s.vm().guard_reserved(0x1f_e000));
    });
}

#[test]
fn demand_fill_failures_are_fatal_and_leave_no_residue() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        s.map_region(NewRegion::new(
            rng(0x40000, 2),
            Protection::RW,
            RegionKind::Heap,
            Backing::Demand,
        ))
        .unwrap();
        s.vm_mut().frames_mut().fail_allocations(0, 1);
        let err = s.handle_fault(&fault(0x40000, 0b110)).unwrap_err();
        assert!(
            matches!(err.reason, FatalReason::DemandFailed(E4Error::Vm(_))),
            "{:?}",
            err.reason
        );
        assert_eq!(s.vm().mapping_count(), 0);
        assert_sound(s);
        assert!(
            matches!(
                s.handle_fault(&fault(0x40000, 0b110)),
                Ok(FaultResolution::DemandFilled { .. })
            ),
            "retry succeeds"
        );
        // A kernel address from user mode is never demand-filled.
        let k = s
            .handle_fault(&fault(0xffff_8000_0000_1000, 0b110))
            .unwrap_err();
        assert_eq!(k.reason, FatalReason::KernelAddressFromUser);
        let bad = s
            .handle_fault(&FaultContext {
                address: 0x40000,
                error_code: 0b000,
                instruction_pointer: 0x1000,
                from_user: true,
                cpu: 0,
            })
            .unwrap_err();
        assert!(matches!(bad.reason, FatalReason::BadContext(_)));
    });
}

#[test]
fn stale_translation_is_flushed_once_then_fatal() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        s.map_region(data(0x50000, 1, Protection::READ)).unwrap();
        s.protect_range(rng(0x50000, 1), Protection::RW).unwrap();
        // Hardware still holds the old read-only entry: a write faults "present".
        let calls = s.vm().tlb().inner().calls;
        let epoch = s.tlb_generation().epoch();
        assert_eq!(
            s.handle_fault(&fault(0x50000, 0b111)).unwrap(),
            FaultResolution::StaleTranslationFlushed { page: 0x50000 }
        );
        assert_eq!(
            s.vm().tlb().inner().calls,
            calls + 1,
            "exactly one local invalidation"
        );
        assert_eq!(s.vm().tlb().inner().pages.last(), Some(&0x50000));
        assert!(s.tlb_generation().epoch() > epoch);
        // The identical fault right after means the flush did not help: fatal.
        let again = s.handle_fault(&fault(0x50000, 0b111)).unwrap_err();
        assert_eq!(again.reason, FatalReason::StaleTranslationPersists);
        // A write to a page whose *region* is read-only is a plain violation.
        s.map_region(data(0x60000, 1, Protection::READ)).unwrap();
        let v = s.handle_fault(&fault(0x60000, 0b111)).unwrap_err();
        assert_eq!(
            v.reason,
            FatalReason::ProtectionViolation(super::permissions::Access::Write)
        );
        // An invalidation failure while handling a stale fault is reported, not hidden.
        s.vm_mut().tlb_mut().inner_mut().fail_once_at = Some(s.vm().tlb().inner().calls);
        let f = s.handle_fault(&fault(0x50000, 0b111)).unwrap_err();
        assert_eq!(f.reason, FatalReason::InvalidationFailed);
    });
}

// ------------------------------------------------- unmap, reclaim, failures

#[test]
fn unmapping_reclaims_tables_and_frames() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        // Two regions in different 2 MiB slots and a third in another 1 GiB slot.
        s.map_region(data(0x20_0000, 2, Protection::RW)).unwrap();
        s.map_region(data(0x40_0000, 2, Protection::RW)).unwrap();
        s.map_region(data(0x4000_0000, 2, Protection::RW)).unwrap();
        let census = table_walk::census(s.vm()).unwrap();
        assert_eq!(
            (census.tables, census.leaves_4k, census.empty_tables),
            (1 + 1 + 2 + 3, 6, 0)
        );
        assert_eq!(s.reclaim().unwrap().consistency.tables, 7);
        let r = s.unmap_region(0x4000_0000).unwrap();
        assert_eq!((r.pages, r.frames_released, r.regions_removed), (2, 2, 1));
        assert_eq!(
            table_walk::census(s.vm()).unwrap().tables,
            1 + 1 + 1 + 2,
            "PD and PT of the far slot are gone"
        );
        s.unmap_region(0x20_0000).unwrap();
        s.unmap_region(0x40_0000).unwrap();
        let census = table_walk::census(s.vm()).unwrap();
        assert_eq!(
            (census.tables, census.leaves_4k),
            (1, 0),
            "only the root remains"
        );
        assert_eq!(s.vm_mut().frames_mut().live(), 1);
        assert_eq!(s.reclaim().unwrap().consistency.regions, 0);
        assert_eq!(
            s.unmap_region(0x20_0000).err(),
            Some(RegionError::NotFound.into())
        );
    });
}

#[test]
fn unmapping_the_middle_of_a_region_splits_it() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        s.map_region(data(0x10000, 8, Protection::RW)).unwrap();
        let r = s.unmap_range(rng(0x13000, 2)).unwrap();
        assert_eq!((r.pages, r.regions_removed), (2, 1));
        let ranges: Vec<_> = s
            .regions()
            .iter()
            .map(|r| (r.range.start(), r.range.end()))
            .collect();
        assert_eq!(ranges, [(0x10000, 0x13000), (0x15000, 0x18000)]);
        assert!(s.vm().translate(0x13000).is_err() && s.vm().translate(0x15000).is_ok());
        assert_eq!(
            s.unmap_range(rng(0x13000, 1)).err(),
            Some(RegionError::Gap.into()),
            "already gone"
        );
        assert_sound(s);
        s.reclaim().unwrap();
    });
}

#[test]
fn quota_is_checked_before_anything_is_touched() {
    big(|| {
        let mut t = new_table();
        let h = t.insert_with(build(0x10_0000, policy(), 3)).unwrap();
        let s = t.get_mut(h).unwrap();
        // Needs PDPT + PD + PT = 3 new tables on top of the root: over a quota of 3.
        let err = s.map_region(data(0x10000, 2, Protection::RW)).unwrap_err();
        assert_eq!(
            err,
            E4Error::Quota(QuotaError::Exceeded {
                needed: 3,
                available: 2
            })
        );
        assert_eq!(s.vm().mapping_count(), 0);
        assert!(s.regions().is_empty());
        assert_eq!(s.scrubber().cleared.len(), 0, "no frame was even allocated");
        assert_eq!(s.vm_mut().frames_mut().live(), 1);
        assert_sound(s);
    });
}

#[test]
fn allocation_failure_mid_population_rolls_everything_back() {
    big(|| {
        // Try every allocation index: tables and data frames both can fail.
        for skip in 0..9 {
            let mut t = new_table();
            let h = add(&mut t, 0x10_0000);
            let s = t.get_mut(h).unwrap();
            s.vm_mut().frames_mut().fail_allocations(skip, 1);
            let outcome = s.map_region(data(0x20_0000, 4, Protection::RW));
            // 3 tables + 4 data frames = 7 allocations; later skips never fire.
            if skip < 7 {
                assert!(
                    matches!(
                        outcome.err(),
                        Some(E4Error::Vm(VmError::Frame | VmError::Capacity))
                    ),
                    "skip {skip}"
                );
                assert_eq!(s.vm().mapping_count(), 0, "skip {skip}");
                assert!(s.regions().is_empty());
                assert_eq!(
                    s.vm_mut().frames_mut().live(),
                    1,
                    "skip {skip}: frames leaked"
                );
                assert_eq!(
                    table_walk::census(s.vm()).unwrap().tables,
                    1,
                    "skip {skip}: tables leaked"
                );
                assert!(!s.is_degraded(), "skip {skip}");
                assert_sound(s);
                // And the very same request now succeeds.
                s.map_region(data(0x20_0000, 4, Protection::RW)).unwrap();
            } else {
                assert!(outcome.is_ok(), "skip {skip}");
            }
            assert_sound(s);
        }
    });
}

#[test]
fn a_failed_unmap_degrades_the_space_until_it_is_cleaned_up() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        s.map_region(data(0x10000, 4, Protection::RW)).unwrap();
        // Let two pages unmap, then fail every invalidation (the VM poisons itself).
        let calls = s.vm().tlb().inner().calls;
        s.vm_mut().tlb_mut().inner_mut().fail_after = Some(2);
        assert!(s.unmap_range(rng(0x10000, 4)).is_err());
        assert!(s.is_degraded());
        assert_eq!(
            s.map_region(data(0x30000, 1, Protection::RW))
                .err()
                .map(|e| matches!(e, E4Error::Degraded | E4Error::Vm(VmError::Poisoned))),
            Some(true)
        );
        let _ = calls;
        s.vm_mut().tlb_mut().inner_mut().fail_after = None;
        assert!(
            s.verify().is_err(),
            "metadata no longer matches the half-unmapped region"
        );
        s.recover().unwrap();
        // Cleanup is allowed while degraded and tolerates the holes.
        s.unmap_region(0x10000).unwrap();
        s.reclaim().unwrap();
        assert!(!s.is_degraded());
        s.map_region(data(0x30000, 1, Protection::RW)).unwrap();
        assert_sound(s);
    });
}

#[test]
fn huge_borrowed_regions_map_verify_and_unmap_whole() {
    big(|| {
        let mut t = new_table();
        let mut p = policy();
        p.allow_user_borrowed = true;
        let h = t.insert_with(build(0x10_0000, p, 40)).unwrap();
        let s = t.get_mut(h).unwrap();
        let mut dev = NewRegion::new(
            rng(0x4000_0000, 1024),
            Protection::RW,
            RegionKind::Device,
            Backing::Borrowed {
                phys_base: 0x8000_0000,
            },
        );
        dev.huge = true;
        s.map_region(dev).unwrap();
        let census = table_walk::census(s.vm()).unwrap();
        assert_eq!(
            (census.leaves_2m, census.leaves_4k, census.tables),
            (2, 0, 3),
            "two 2 MiB leaves under PML4/PDPT/PD"
        );
        let tr = s.vm().translate(0x4000_0000 + MIB2 + 0x123).unwrap();
        assert_eq!(tr.physical, 0x8000_0000 + MIB2 + 0x123);
        assert_sound(s);
        s.reclaim().unwrap();
        // F4 offers no splitting: protect and partial unmap are refused, not faked.
        assert_eq!(
            s.protect_range(rng(0x4000_0000, 512), Protection::READ)
                .err(),
            Some(E4Error::HugeBoundary)
        );
        assert_eq!(
            s.unmap_range(rng(0x4000_0000, 256)).err(),
            Some(E4Error::HugeBoundary)
        );
        assert_eq!(s.vm().mapping_count(), 2, "nothing changed");
        let r = s.unmap_region(0x4000_0000).unwrap();
        assert_eq!(r.pages, 1024);
        assert_eq!(table_walk::census(s.vm()).unwrap().tables, 1);
        // Misaligned huge requests are rejected up front.
        let mut bad = NewRegion::new(
            rng(0x4000_1000, 512),
            Protection::RW,
            RegionKind::Device,
            Backing::Borrowed {
                phys_base: 0x8000_0000,
            },
        );
        bad.huge = true;
        assert!(matches!(s.map_region(bad).err(), Some(E4Error::Config(_))));
    });
}

// ---------------------------------------------------- TLB and activation

#[test]
fn tlb_generation_tracks_changes_and_remote_work_stays_pending() {
    big(|| {
        let mut t = new_table();
        let h = add(&mut t, 0x10_0000);
        let s = t.get_mut(h).unwrap();
        s.map_region(data(0x10000, 2, Protection::RW)).unwrap();
        let e0 = s.tlb_generation().epoch();
        s.protect_range(rng(0x10000, 2), Protection::READ).unwrap();
        let e1 = s.tlb_generation().epoch();
        assert!(e1 > e0, "protection change advanced the epoch");
        assert!(s.tlb_generation().is_synced(0).unwrap());
        let pages = &s.vm().tlb().inner().pages;
        assert_eq!(
            &pages[pages.len() - 2..],
            &[0x10000, 0x11000],
            "one invalidation per changed page"
        );
        // Pretend cpu 1 runs the space: the next change owes it a shootdown.
        s.vm_mut().tlb_mut().generation_mut().activate(1).unwrap();
        s.protect_range(rng(0x10000, 1), Protection::RW).unwrap();
        assert_eq!(s.tlb_generation().remote_pending(), 0b10);
        assert!(!s.tlb().remote_batch().is_empty());
        // No SMP hook exists: the work cannot be claimed done, and destroy refuses.
        assert_eq!(
            s.vm_mut()
                .tlb_mut()
                .request_remote(&mut super::tlb::NoSmp)
                .err(),
            Some(super::tlb::ShootdownError::Unsupported)
        );
        assert_eq!(
            s.destroy().err(),
            Some(E4Error::Tlb(
                super::tlb_generation::TlbGenError::RemotePending
            ))
        );
        s.vm_mut().tlb_mut().acknowledge_remote(1).unwrap();
        s.vm_mut().tlb_mut().generation_mut().deactivate(1).unwrap();
        s.destroy().unwrap();
    });
}

#[test]
fn activation_switches_validates_and_unwinds_on_failure() {
    big(|| {
        let mut t = new_table();
        let a = add(&mut t, 0x10_0000);
        let b = add(&mut t, 0x80_0000);
        let kernel_root = 0x1000;
        let mut m = ActivationManager::new(HostLoader::new(kernel_root));
        let ra = t.get(a).unwrap().root_physical();
        let rb = t.get(b).unwrap().root_physical();

        // First activation on cpu 0.
        let rep = m.activate(&mut t, 0, a).unwrap();
        assert_eq!(
            (rep.root, rep.previous, rep.flush_was_required),
            (ra, None, false)
        );
        assert_eq!(m.loader().loads, [ra]);
        assert_eq!(t.get(a).unwrap().lifecycle().activations(), 1);
        assert_eq!(t.get(a).unwrap().tlb_generation().active_mask(), 1);
        assert_eq!(
            m.activate(&mut t, 0, a).err(),
            Some(ActivationError::AlreadyActive)
        );

        // Changes while A runs, then switch to B: A is released, B takes over.
        t.get_mut(a)
            .unwrap()
            .map_region(data(0x10000, 1, Protection::RW))
            .unwrap();
        let rep = m.activate(&mut t, 0, b).unwrap();
        assert_eq!((rep.root, rep.previous), (rb, Some(a)));
        assert_eq!(t.get(a).unwrap().lifecycle().activations(), 0);
        assert_eq!(t.get(a).unwrap().tlb_generation().active_mask(), 0);
        assert_eq!(t.get(b).unwrap().lifecycle().activations(), 1);
        assert_eq!(m.running_on(0), Some(b));

        // A running space cannot be destroyed; an idle one can, and its handle dies.
        assert_eq!(
            m.destroy_space(&mut t, b).err(),
            Some(E4Error::Activation(ActivationError::SpaceInUse))
        );
        m.destroy_space(&mut t, a).unwrap();
        assert_eq!(t.get(a).err(), Some(HandleError::Stale));
        assert_eq!(
            m.activate(&mut t, 0, a).err(),
            Some(ActivationError::Handle(HandleError::Stale))
        );

        // Release cpu 0 so the remaining checks start from the kernel root.
        assert_eq!(m.deactivate(&mut t, 0, kernel_root, LIMIT).unwrap(), b);

        // A refusing loader leaves every counter as it was.
        let c = add(&mut t, 0x100_0000);
        m.loader_mut().refuse = true;
        assert_eq!(
            m.activate(&mut t, 0, c).err(),
            Some(ActivationError::Loader(
                super::activation::LoadError::Rejected
            ))
        );
        assert_eq!(t.get(c).unwrap().lifecycle().activations(), 0);
        assert_eq!(t.get(c).unwrap().tlb_generation().active_mask(), 0);
        assert_eq!(m.running_on(0), None);
        m.loader_mut().refuse = false;

        // Somebody changed CR3 behind our back: refuse to build on that.
        m.loader_mut().root = 0x7000;
        assert_eq!(
            m.activate(&mut t, 0, c).err(),
            Some(ActivationError::UnexpectedCurrentRoot {
                expected: kernel_root,
                found: 0x7000
            })
        );
        m.loader_mut().root = kernel_root;

        // A loader that reports a different root than requested is caught.
        m.loader_mut().misreport = Some(0x9000);
        assert!(matches!(
            m.activate(&mut t, 0, c).err(),
            Some(ActivationError::LoadMismatch { found: 0x9000, .. })
        ));
        assert_eq!(t.get(c).unwrap().lifecycle().activations(), 0);
        assert_eq!(t.get(c).unwrap().tlb_generation().active_mask(), 0);
        let mut fresh = HostLoader::new(kernel_root);
        fresh.loads.clear();
        let mut m = ActivationManager::new(fresh);

        // Deactivation returns the CPU to the kernel root and releases the space.
        m.activate(&mut t, 0, c).unwrap();
        assert_eq!(
            m.deactivate(&mut t, 0, 0, LIMIT).err(),
            Some(ActivationError::Root(super::activation::RootError::Null))
        );
        assert_eq!(
            m.running_on(0),
            Some(c),
            "a bad fallback root changes nothing"
        );
        assert_eq!(m.deactivate(&mut t, 0, kernel_root, LIMIT).unwrap(), c);
        assert_eq!(m.loader().root, kernel_root);
        assert_eq!(
            m.deactivate(&mut t, 0, kernel_root, LIMIT).err(),
            Some(ActivationError::NothingActive)
        );
    });
}

#[test]
fn a_cpu_that_missed_invalidations_must_flush_on_activation() {
    big(|| {
        let mut t = new_table();
        let a = add(&mut t, 0x10_0000);
        let mut m = ActivationManager::new(HostLoader::new(0x1000));
        m.activate(&mut t, 1, a).unwrap();
        m.deactivate(&mut t, 1, 0x1000, LIMIT).unwrap();
        // The space changes while cpu 1 is away.
        let s = t.get_mut(a).unwrap();
        s.map_region(data(0x10000, 1, Protection::RW)).unwrap();
        s.protect_range(rng(0x10000, 1), Protection::READ).unwrap();
        let rep = m.activate(&mut t, 1, a).unwrap();
        assert!(rep.flush_was_required, "cpu 1 is behind the space's epoch");
        assert!(
            t.get(a).unwrap().tlb_generation().is_synced(1).unwrap(),
            "the root load synchronized it"
        );
        // Unhealthy spaces are not activatable.
        m.deactivate(&mut t, 1, 0x1000, LIMIT).unwrap();
        let s = t.get_mut(a).unwrap();
        s.vm_mut().tlb_mut().inner_mut().fail_after = Some(0);
        let _ = s.protect_range(rng(0x10000, 1), Protection::RW);
        assert!(!matches!(s.vm().health(), VmHealth::Healthy) || s.is_degraded());
        assert_eq!(
            m.activate(&mut t, 1, a).err(),
            Some(ActivationError::Unhealthy)
        );
    });
}

#[test]
fn identical_roots_are_detected_as_an_isolation_violation() {
    big(|| {
        let mut t = new_table();
        add(&mut t, 0x10_0000);
        add(&mut t, 0x10_0000); // same frame base: both spaces would share a root
        assert!(!t.roots_distinct());
    });
}

// ------------------------------------------------ real allocator + injection

mod hardware_model {
    use super::*;
    use crate::e3::vm::{
        frame_source::AllocatorFrameSource,
        mission_f::{
            fault_inject::{InjectBackend, InjectFrames, InjectTlb},
            hardware::MappedWindowBackend,
            mapped_window::MappedPhysicalWindow,
        },
    };
    use crate::e4::scrub::WindowScrubber;
    use crate::frame_alloc::{FrameAllocator, FrameRange};

    #[repr(align(4096))]
    struct Page([u8; 4096]);
    const PHYS: u64 = 0x0200_0000;
    const PAGES: u64 = 64;

    type Src<'a> = InjectFrames<AllocatorFrameSource<'a, 32, 64, 32>>;
    type Mem = InjectBackend<MappedWindowBackend<32>>;
    type Tlb = InjectTlb<RecordingTlb>;
    type Hw<'a> = AddressSpace<Src<'a>, Mem, Tlb, WindowScrubber, 32, 64, 16>;

    struct Rig {
        mem: Box<[Page]>,
        allocator: FrameAllocator<32, 64>,
    }

    fn rig(fill: u8) -> Rig {
        let mem: Box<[Page]> = (0..PAGES).map(|_| Page([fill; 4096])).collect();
        let mut allocator = FrameAllocator::<32, 64>::new();
        allocator
            .add_range(FrameRange::new(PHYS, PAGES).unwrap())
            .unwrap();
        Rig { mem, allocator }
    }

    fn window(mem: &mut [Page]) -> MappedPhysicalWindow {
        // SAFETY: `mem` is a live, page-aligned, writable buffer standing in for the
        // physical range at PHYS; the test keeps it alive and alone writes through it.
        unsafe { MappedPhysicalWindow::new(PHYS, PAGES * 4096, mem.as_mut_ptr().cast()).unwrap() }
    }

    fn create<'a>(allocator: &'a mut FrameAllocator<32, 64>, mem: &mut [Page]) -> Hw<'a> {
        // SAFETY: as above; the backend and the scrubber use separate window values
        // over the same buffer and never run concurrently.
        let backend = unsafe { MappedWindowBackend::<32>::new(window(mem)) };
        let mut t = SpaceTable::<(), 1>::new();
        t.insert_with::<()>(|_| Ok(())).unwrap();
        let handle = t.handles().next().unwrap();
        Hw::create(
            handle,
            InjectFrames::new(AllocatorFrameSource::new(allocator)),
            InjectBackend::new(backend),
            InjectTlb::new(RecordingTlb::default()),
            // SAFETY: this test owns the backing buffer; the backend and scrubber
            // aliases are never accessed concurrently.
            unsafe { WindowScrubber::new(window(mem)) },
            CFG,
            policy(),
            TableQuota::new(24),
            0,
        )
        .map_err(|f| f.error)
        .unwrap()
    }

    #[test]
    fn anonymous_memory_is_really_zeroed_and_everything_is_returned() {
        big(|| {
            let mut r = rig(0xAA);
            let base = r.mem.as_ptr() as *const u8;
            {
                let mut s = create(&mut r.allocator, &mut r.mem);
                s.map_region(data(0x10000, 3, Protection::RW)).unwrap();
                for va in [0x10000u64, 0x11000, 0x12000] {
                    let phys = s.vm().translate(va).unwrap().physical;
                    let off = (phys - PHYS) as usize;
                    // SAFETY: `off + 4096` is inside the heap buffer owned by `r`.
                    let bytes = unsafe { std::slice::from_raw_parts(base.add(off), 4096) };
                    assert!(
                        bytes.iter().all(|b| *b == 0),
                        "frame {phys:#x} was not zeroed"
                    );
                }
                s.verify().unwrap();
                s.reclaim().unwrap();
                s.destroy().unwrap();
            }
            assert_eq!(
                r.allocator.allocated_pages(),
                0,
                "tables and data frames all returned"
            );
            r.allocator.audit().unwrap();
        });
    }

    /// One scripted lifetime: build, split, fault, shrink, tear down.
    fn workload(s: &mut Hw<'_>) -> Vec<Result<(), E4Error>> {
        let mut out = Vec::new();
        let mut step = |s: &mut Hw<'_>, r: Result<(), E4Error>| {
            // Whenever nothing is degraded and the VM says healthy, the regions and the
            // raw page tables must agree exactly.
            if !s.is_degraded() && s.vm().health() == VmHealth::Healthy {
                s.verify().expect("healthy, non-degraded space must verify");
            }
            out.push(r);
        };
        let r = s.map_region(data(0x20_0000, 4, Protection::RW)).map(|_| ());
        step(s, r);
        let r = s
            .protect_range(rng(0x20_1000, 2), Protection::READ)
            .map(|_| ());
        step(s, r);
        let r = s
            .map_guarded_stack(0x40_0000, 3, 1, Backing::Demand)
            .map(|_| ());
        step(s, r);
        let r = s
            .handle_fault(&fault(0x40_2ff0, 0b110))
            .map(|_| ())
            .map_err(|f| match f.reason {
                FatalReason::DemandFailed(e) => e,
                _ => E4Error::Config("fatal fault"),
            });
        step(s, r);
        let r = s.unmap_range(rng(0x20_1000, 2)).map(|_| ());
        step(s, r);
        let r = s
            .map_region(NewRegion::new(
                rng(0x60_0000, 2),
                Protection::RX,
                RegionKind::Code,
                Backing::Anonymous,
            ))
            .map(|_| ());
        step(s, r);
        let r = s.unmap_range(rng(0x40_0000, 3)).map(|_| ());
        step(s, r);
        out
    }

    const CHANNELS: usize = 7;
    fn arm(s: &mut Hw<'_>, channel: usize, skip: usize, count: usize) {
        match channel {
            0 => s.vm_mut().frames_mut().fail_allocate.arm(skip, count),
            1 => s.vm_mut().frames_mut().reject_validate.arm(skip, count),
            2 => s.vm_mut().frames_mut().fail_release.arm(skip, count),
            3 => s.vm_mut().backend_mut().fail_register.arm(skip, count),
            4 => s.vm_mut().backend_mut().fail_write.arm(skip, count),
            5 => s.vm_mut().backend_mut().fail_unregister.arm(skip, count),
            _ => s.vm_mut().tlb_mut().inner_mut().fail.arm(skip, count),
        }
    }
    fn seen(s: &mut Hw<'_>, channel: usize) -> usize {
        match channel {
            0 => s.vm_mut().frames_mut().fail_allocate.seen(),
            1 => s.vm_mut().frames_mut().reject_validate.seen(),
            2 => s.vm_mut().frames_mut().fail_release.seen(),
            3 => s.vm_mut().backend_mut().fail_register.seen(),
            4 => s.vm_mut().backend_mut().fail_write.seen(),
            5 => s.vm_mut().backend_mut().fail_unregister.seen(),
            _ => s.vm_mut().tlb_mut().inner_mut().fail.seen(),
        }
    }
    fn reset(s: &mut Hw<'_>) {
        s.vm_mut().frames_mut().fail_allocate.reset_seen();
        s.vm_mut().frames_mut().reject_validate.reset_seen();
        s.vm_mut().frames_mut().fail_release.reset_seen();
        s.vm_mut().backend_mut().fail_register.reset_seen();
        s.vm_mut().backend_mut().fail_write.reset_seen();
        s.vm_mut().backend_mut().fail_unregister.reset_seen();
        s.vm_mut().tlb_mut().inner_mut().fail.reset_seen();
    }

    /// Runs the workload once with an optional injection and then insists that the
    /// space can always be cleaned up and that no frame is ever lost.
    fn one_run(
        channel_index: Option<(usize, usize, bool)>,
        calls: &mut [usize; CHANNELS],
    ) -> Vec<Result<(), E4Error>> {
        let mut r = rig(0x5A);
        let results;
        {
            let mut s = create(&mut r.allocator, &mut r.mem);
            reset(&mut s);
            if let Some((c, i, persistent)) = channel_index {
                arm(&mut s, c, i, if persistent { 1_000_000 } else { 1 });
            }
            results = workload(&mut s);
            if channel_index.is_none() {
                for (c, slot) in calls.iter_mut().enumerate() {
                    *slot = seen(&mut s, c);
                }
            }
            for c in 0..CHANNELS {
                arm(&mut s, c, 0, 0);
            }
            // After the faults stop, recovery + destroy must always succeed.
            let _ = s.recover();
            let mut destroyed = s.destroy();
            if destroyed.is_err() {
                let _ = s.recover();
                destroyed = s.destroy();
            }
            assert!(
                destroyed.is_ok(),
                "destroy after {channel_index:?} failed: {:?}",
                destroyed.err()
            );
        }
        assert_eq!(
            r.allocator.allocated_pages(),
            0,
            "frames leaked after {channel_index:?}"
        );
        r.allocator.audit().unwrap();
        results
    }

    #[test]
    fn dry_run_succeeds_everywhere() {
        big(|| {
            let mut calls = [0; CHANNELS];
            let results = one_run(None, &mut calls);
            assert!(results.iter().all(Result::is_ok), "{results:?}");
            assert!(
                calls.iter().all(|c| *c > 0),
                "every channel is exercised: {calls:?}"
            );
        });
    }

    #[test]
    fn every_injection_point_leaves_a_consistent_recoverable_space() {
        big(|| {
            let mut calls = [0; CHANNELS];
            one_run(None, &mut calls);
            let (mut points, mut failures) = (0usize, 0usize);
            for (channel, &count) in calls.iter().enumerate() {
                for index in 0..count {
                    for persistent in [false, true] {
                        let mut ignore = [0; CHANNELS];
                        let results = one_run(Some((channel, index, persistent)), &mut ignore);
                        failures += results.iter().filter(|r| r.is_err()).count();
                    }
                    points += 1;
                }
            }
            assert!(points >= 50, "only {points} injection points: {calls:?}");
            assert!(
                failures > points,
                "injection must actually fail operations ({failures} failures)"
            );
            std::println!("F4 sweep: {points} points over {calls:?}, {failures} failed operations");
        });
    }
}

// ----------------------------------------------- E3/E4 over H2-owned frames
mod h2_owned {
    use super::*;
    use crate::e3::vm::h2_frame_source::H2FrameSource;
    use crate::frame_alloc::{FrameAllocator, FrameRange};
    use crate::h2::{FrameOwner, H2Memory};

    type Sp<'m, 'a> = AddressSpace<
        H2FrameSource<'m, 'a, 8, 32, 64, 48>,
        MockBackend<48>,
        RecordingTlb,
        RecScrub,
        48,
        128,
        32,
    >;

    fn allocator(pages: u64) -> FrameAllocator<8, 32> {
        let mut a = FrameAllocator::new();
        a.add_range(FrameRange::new(0x40_0000, pages).unwrap())
            .unwrap();
        a
    }

    fn create<'m, 'a>(
        m: &'m mut H2Memory<'a, 8, 32, 64>,
    ) -> (Box<SpaceTable<Sp<'m, 'a>, 2>>, SpaceHandle) {
        let mut t: Box<SpaceTable<Sp<'m, 'a>, 2>> = Box::new(SpaceTable::new());
        let h = t
            .insert_with(|h| {
                Sp::create(
                    h,
                    H2FrameSource::new(m, FrameOwner::Process(1)),
                    MockBackend::new(),
                    RecordingTlb::default(),
                    RecScrub::default(),
                    CFG,
                    policy(),
                    TableQuota::new(40),
                    0,
                )
                .map_err(|f| f.error)
            })
            .unwrap();
        (t, h)
    }

    #[test]
    fn an_address_space_runs_on_h2_frames_and_returns_every_frame() {
        big(|| {
            let mut a = allocator(32);
            let baseline = a.free_pages();
            {
                let mut m = H2Memory::<8, 32, 64>::new(&mut a);
                {
                    let (mut t, h) = create(&mut m);
                    let s = t.get_mut(h).unwrap();
                    s.map_region(data(0x20_0000, 3, Protection::RW)).unwrap();
                    assert_eq!(s.scrubber().cleared.len(), 3, "every data frame scrubbed");
                    for va in [0x20_0000u64, 0x20_1000, 0x20_2000] {
                        let phys = s.vm().translate(va).unwrap().physical;
                        assert!(s.scrubber().cleared.contains(&phys));
                    }
                    s.reclaim().unwrap();
                    let r = s.unmap_region(0x20_0000).unwrap();
                    assert_eq!((r.pages, r.frames_released), (3, 3));
                    s.map_region(data(0x40_0000, 2, Protection::RW)).unwrap();
                    let d = s.destroy().unwrap();
                    assert_eq!(d.frames_released, 2);
                }
                assert_eq!(m.stats().ownership.live_allocations, 0);
                m.audit().unwrap();
                m.shutdown().unwrap();
            }
            assert_eq!(a.free_pages(), baseline, "H1 allocator fully restored");
        });
    }

    #[test]
    fn h2_exhaustion_mid_population_rolls_back_and_leaks_nothing() {
        big(|| {
            // root + PDPT + PD + PT = 4 table frames, leaving 2 for data.
            let mut a = allocator(6);
            let baseline = a.free_pages();
            {
                let mut m = H2Memory::<8, 32, 64>::new(&mut a);
                {
                    let (mut t, h) = create(&mut m);
                    let s = t.get_mut(h).unwrap();
                    let err = s.map_region(data(0x20_0000, 4, Protection::RW));
                    assert!(err.is_err(), "4 data pages cannot fit in 2 frames");
                    assert_eq!(s.vm().mapping_count(), 0, "no partial population");
                    assert_eq!(s.vm().health(), VmHealth::Healthy);
                    s.reclaim().unwrap();
                    assert!(
                        s.map_region(data(0x20_0000, 2, Protection::RW)).is_ok(),
                        "the space is still usable after the rollback"
                    );
                    s.destroy().unwrap();
                }
                assert_eq!(m.stats().ownership.live_allocations, 0);
                m.shutdown().unwrap();
            }
            assert_eq!(a.free_pages(), baseline);
        });
    }
}
