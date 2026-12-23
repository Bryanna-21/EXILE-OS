//! U4 host tests. They run against the real U2 segment/layout/table-walk/transaction code and the
//! real U3 geometry and `kstack` pool; page tables live in a fake physical arena.
use super::Error;
use super::bringup::{Bringup, Phase};
use super::cause::{Cause, classify_double_fault, classify_page_fault};
use super::diagnosis::{FaultInput, diagnose};
use super::handler_check::{VECTORS, validate_table, verify_executable};
use super::live_check::{count, verify_objects};
use super::pf_error::{Access, PfError};
use super::region::{Region, RegionMap};
use super::report::{Sink, region_name, write_diagnosis};
use super::trap_memory::{MAX_OBJECTS, TrapMemory};
use crate::u2::layout::{DIRECT_MAP_BASE, KERNEL_IMAGE_BASE, KSTACK_AREA_BASE};
use crate::u2::mapping_apply::map_page;
use crate::u2::mapping_plan::{PERMS_DATA, PERMS_RODATA, PERMS_TEXT};
use crate::u2::mapping_transaction::with_txn;
use crate::u2::mock::{ARENA_BASE, ArenaPhys, FakeFrames, sample_symbols};
use crate::u2::segments::KernelSegments;
use crate::u2::table_allocator::TableFrames;
use crate::u2::table_walk::{ADDR_MASK, index};
use crate::u3::Geometry;

const ROOT: u64 = ARENA_BASE;

fn segments() -> KernelSegments {
    KernelSegments::from_symbols(&sample_symbols()).unwrap()
}
fn geometry() -> Geometry {
    Geometry::new(16384, 4).unwrap()
}
fn map() -> RegionMap {
    RegionMap::new(segments(), Some(geometry())).unwrap()
}
fn text(off: u64) -> u64 {
    KERNEL_IMAGE_BASE + 0x11_0000 + off
}

struct Str(String);
impl Sink for Str {
    fn str(&mut self, s: &str) {
        self.0.push_str(s)
    }
    fn hex(&mut self, v: u64, d: u32) {
        self.0
            .push_str(&format!("{:0width$x}", v, width = d as usize));
    }
}

// ---- pf_error ----------------------------------------------------------------------------------

#[test]
fn pf_error_decodes_every_defined_bit() {
    let e = PfError::decode(0b1111_1111 & !0x80).unwrap();
    assert!(
        e.present
            && e.write
            && e.user
            && e.reserved
            && e.instruction
            && e.protection_key
            && e.shadow_stack
    );
    assert!(!e.sgx);
    assert!(PfError::decode(1 << 15).unwrap().sgx);
    let none = PfError::decode(0).unwrap();
    assert!(!none.present && !none.write && !none.user);
}

#[test]
fn pf_error_rejects_undefined_bits() {
    for bit in [7u32, 8, 14, 16, 31, 63] {
        assert_eq!(
            PfError::decode(1u64 << bit),
            Err(Error::BadErrorCode),
            "bit {bit}"
        );
    }
}

#[test]
fn pf_access_prefers_fetch_over_write() {
    assert_eq!(PfError::decode(0x10).unwrap().access(), Access::Fetch);
    assert_eq!(PfError::decode(0x12).unwrap().access(), Access::Fetch);
    assert_eq!(PfError::decode(0x02).unwrap().access(), Access::Write);
    assert_eq!(PfError::decode(0x01).unwrap().access(), Access::Read);
}

// ---- region ------------------------------------------------------------------------------------

#[test]
fn region_classifies_the_image_segments_exactly_at_their_boundaries() {
    let m = map();
    let s = segments();
    assert_eq!(m.classify(s.text.start().get()), Region::Text);
    assert_eq!(m.classify(s.text.end().get() - 1), Region::Text);
    assert_eq!(m.classify(s.rodata.start().get()), Region::Rodata);
    assert_eq!(m.classify(s.rodata.end().get() - 1), Region::Rodata);
    assert_eq!(m.classify(s.data.start().get()), Region::Data);
    assert_eq!(m.classify(s.guard.start().get()), Region::BootGuard);
    assert_eq!(m.classify(s.guard.end().get() - 1), Region::BootGuard);
    assert_eq!(m.classify(s.stack.start().get()), Region::BootStack);
    assert_eq!(m.classify(s.stack.end().get() - 1), Region::BootStack);
    assert_eq!(m.classify(s.stack.end().get()), Region::KernelOther);
}

#[test]
fn region_classifies_halves_null_and_direct_map() {
    let m = map();
    assert_eq!(m.classify(0), Region::Null);
    assert_eq!(m.classify(0xfff), Region::Null);
    assert_eq!(m.classify(0x1000), Region::User);
    assert_eq!(m.classify(0x0000_7fff_ffff_ffff), Region::User);
    assert_eq!(m.classify(0x0000_8000_0000_0000), Region::NonCanonical);
    assert_eq!(m.classify(0xffff_7fff_ffff_ffff), Region::NonCanonical);
    assert_eq!(m.classify(DIRECT_MAP_BASE), Region::DirectMap);
    assert_eq!(
        m.classify(DIRECT_MAP_BASE + (1 << 30) - 1),
        Region::DirectMap
    );
    assert_eq!(m.classify(DIRECT_MAP_BASE + (1 << 30)), Region::KernelOther);
}

#[test]
fn region_matches_the_real_u3_stack_pool_layout() {
    // Cross-check against kstack::StackPool, the allocator U3 actually uses.
    let g = geometry();
    let span = g.span();
    let mut pool =
        crate::kstack::StackPool::new(g.base(), span, g.stack_bytes(), g.base() + span).unwrap();
    let m = map();
    let tokens: Vec<_> = (0..g.slots()).map(|_| pool.alloc().unwrap()).collect();
    for t in &tokens {
        let s = t.slot();
        assert_eq!(m.classify(t.guard_base()), Region::StackGuard { slot: s });
        assert_eq!(m.classify(t.base() - 1), Region::StackGuard { slot: s });
        assert_eq!(m.classify(t.base()), Region::StackBody { slot: s });
        assert_eq!(m.classify(t.top() - 1), Region::StackBody { slot: s });
        assert_eq!(
            m.guard_range(Region::StackGuard { slot: s }),
            Some((t.guard_base(), t.base()))
        );
    }
    assert_eq!(m.classify(g.base() + span), Region::StackWindowUnused);
    assert_eq!(m.classify(KSTACK_AREA_BASE + (4 << 20)), Region::StackArea);
}

#[test]
fn region_without_u3_treats_the_window_as_generic_stack_area() {
    let m = RegionMap::new(segments(), None).unwrap();
    assert_eq!(m.classify(KSTACK_AREA_BASE + 4096), Region::StackArea);
}

// ---- cause -------------------------------------------------------------------------------------

fn pf(code: u64) -> PfError {
    PfError::decode(code).unwrap()
}

#[test]
fn write_to_text_and_rodata_are_write_violations() {
    let m = map();
    let s = segments();
    assert_eq!(
        classify_page_fault(&m, pf(0x3), s.text.start().get() + 8, 0),
        Cause::WriteToReadOnly(Region::Text)
    );
    assert_eq!(
        classify_page_fault(&m, pf(0x3), s.rodata.start().get(), 0),
        Cause::WriteToReadOnly(Region::Rodata)
    );
}

#[test]
fn fetch_from_data_and_stack_is_an_nx_violation() {
    let m = map();
    let s = segments();
    assert_eq!(
        classify_page_fault(&m, pf(0x11), s.data.start().get(), 0),
        Cause::ExecuteNonExecutable(Region::Data)
    );
    assert_eq!(
        classify_page_fault(&m, pf(0x11), s.stack.start().get(), 0),
        Cause::ExecuteNonExecutable(Region::BootStack)
    );
    assert_eq!(
        classify_page_fault(&m, pf(0x11), DIRECT_MAP_BASE + 0x2000, 0),
        Cause::ExecuteNonExecutable(Region::DirectMap)
    );
}

#[test]
fn guard_hit_with_rsp_at_the_guard_is_a_stack_overflow() {
    let m = map();
    let g = segments().guard;
    let (gs, ge) = (g.start().get(), g.end().get());
    // Not present, write (push), RSP exactly at the end of the guard and inside it.
    for rsp in [ge, ge - 8, gs] {
        assert_eq!(
            classify_page_fault(&m, pf(0x2), ge - 8, rsp),
            Cause::StackOverflow {
                boot: true,
                slot: None
            },
            "rsp={rsp:#x}"
        );
    }
}

#[test]
fn guard_hit_with_rsp_elsewhere_is_a_wild_pointer_not_an_overflow() {
    let m = map();
    let g = segments().guard;
    let c = classify_page_fault(
        &m,
        pf(0x2),
        g.start().get() + 16,
        segments().stack.end().get() - 64,
    );
    assert_eq!(
        c,
        Cause::GuardPageAccess {
            boot: true,
            slot: None
        }
    );
    assert!(!c.is_stack_overflow());
}

#[test]
fn u3_guard_overflow_names_the_slot() {
    let m = map();
    let g = geometry();
    let slot_bytes = g.stack_bytes() + 4096;
    for slot in 0..g.slots() {
        let guard = g.base() + slot as u64 * slot_bytes;
        let c = classify_page_fault(&m, pf(0x2), guard + 0xff8, guard + 4096);
        assert_eq!(
            c,
            Cause::StackOverflow {
                boot: false,
                slot: Some(slot)
            }
        );
    }
    // Overflow of slot 1 reported while RSP is still inside slot 0's stack: wild pointer.
    let guard1 = g.base() + slot_bytes;
    let rsp_in_slot0 = g.base() + 4096 + 100;
    assert_eq!(
        classify_page_fault(&m, pf(0x2), guard1 + 8, rsp_in_slot0),
        Cause::GuardPageAccess {
            boot: false,
            slot: Some(1)
        }
    );
}

#[test]
fn null_user_noncanonical_reserved_and_unmapped_causes() {
    let m = map();
    assert_eq!(
        classify_page_fault(&m, pf(0x2), 0, 0),
        Cause::NullDereference(Access::Write)
    );
    assert_eq!(
        classify_page_fault(&m, pf(0x0), 8, 0),
        Cause::NullDereference(Access::Read)
    );
    assert_eq!(
        classify_page_fault(&m, pf(0x0), 0x40_0000, 0),
        Cause::UserAddressFromKernel(Access::Read)
    );
    assert_eq!(
        classify_page_fault(&m, pf(0x0), 0x0000_9000_0000_0000, 0),
        Cause::NonCanonicalAddress
    );
    assert_eq!(
        classify_page_fault(&m, pf(0x9), text(0), 0),
        Cause::ReservedBitViolation
    );
    assert_eq!(
        classify_page_fault(&m, pf(0x0), 0xffff_9000_0000_0000, 0),
        Cause::NotPresent(Region::KernelOther, Access::Read)
    );
    assert_eq!(
        classify_page_fault(&m, pf(0x1), segments().data.start().get(), 0),
        Cause::ProtectionViolation(Region::Data, Access::Read)
    );
}

#[test]
fn double_fault_is_an_overflow_only_when_cr2_and_rsp_agree() {
    let m = map();
    let g = geometry();
    let guard = g.base() + 2 * (g.stack_bytes() + 4096);
    assert_eq!(
        classify_double_fault(&m, guard + 8, guard + 4096),
        Cause::StackOverflow {
            boot: false,
            slot: Some(2)
        }
    );
    // Stale CR2 pointing at a guard while RSP is somewhere unrelated: do not claim an overflow.
    assert_eq!(
        classify_double_fault(&m, guard + 8, segments().stack.end().get() - 16),
        Cause::DoubleFault
    );
    assert_eq!(
        classify_double_fault(&m, text(0), text(0)),
        Cause::DoubleFault
    );
}

// ---- diagnosis and report ----------------------------------------------------------------------

#[test]
fn diagnosis_of_a_text_write_page_fault() {
    let m = map();
    let d = diagnose(
        &m,
        FaultInput {
            vector: 14,
            error_code: 3,
            cr2: text(0x10),
            rip: text(0x40),
            rsp: segments().stack.end().get() - 32,
        },
    )
    .unwrap();
    assert_eq!(d.cause, Cause::WriteToReadOnly(Region::Text));
    assert_eq!(d.address_region, Some(Region::Text));
    assert_eq!(d.rip_region, Region::Text);
    assert_eq!(d.cr2, text(0x10));
}

#[test]
fn diagnosis_rejects_a_corrupt_error_code_and_zeroes_cr2_for_other_vectors() {
    let m = map();
    let bad = FaultInput {
        vector: 14,
        error_code: 1 << 40,
        cr2: 0,
        rip: text(0),
        rsp: 0,
    };
    assert_eq!(diagnose(&m, bad).unwrap_err(), Error::BadErrorCode);
    let gp = diagnose(
        &m,
        FaultInput {
            vector: 13,
            error_code: 0,
            cr2: 0x1234,
            rip: text(8),
            rsp: 0,
        },
    )
    .unwrap();
    assert_eq!(
        (gp.cause, gp.cr2, gp.address_region),
        (Cause::GeneralProtection, 0, None)
    );
    let other = diagnose(
        &m,
        FaultInput {
            vector: 6,
            error_code: 0,
            cr2: 0x55,
            rip: text(8),
            rsp: 0,
        },
    )
    .unwrap();
    assert_eq!((other.cause, other.cr2), (Cause::Other, 0));
}

#[test]
fn diagnosis_of_a_u3_overflow_through_a_double_fault() {
    let m = map();
    let g = geometry();
    let guard = g.base();
    let d = diagnose(
        &m,
        FaultInput {
            vector: 8,
            error_code: 0,
            cr2: guard + 0xff8,
            rip: text(0x20),
            rsp: guard + 4096,
        },
    )
    .unwrap();
    assert!(d.cause.is_stack_overflow());
    assert_eq!(d.address_region, Some(Region::StackGuard { slot: 0 }));
}

#[test]
fn report_has_the_exact_documented_shape() {
    let m = map();
    let g = geometry();
    let guard = g.base() + (g.stack_bytes() + 4096);
    let d = diagnose(
        &m,
        FaultInput {
            vector: 14,
            error_code: 2,
            cr2: guard + 0xff8,
            rip: text(0x44),
            rsp: guard + 4096,
        },
    )
    .unwrap();
    let mut s = Str(String::new());
    write_diagnosis(&d, &mut s);
    let expect = format!(
        "EUK: U4 fault vec=0e err=0002 cr2={:016x} rip={:016x} rsp={:016x} cause=stack-overflow region=u3-stack-guard rip-region=kernel-text slot=1\n",
        guard + 0xff8,
        text(0x44),
        guard + 4096
    );
    assert_eq!(s.0, expect);
    let gp = diagnose(
        &m,
        FaultInput {
            vector: 13,
            error_code: 0,
            cr2: 0,
            rip: text(0),
            rsp: 0,
        },
    )
    .unwrap();
    let mut s2 = Str(String::new());
    write_diagnosis(&gp, &mut s2);
    assert!(s2.0.contains("cause=general-protection region=n/a") && !s2.0.contains("slot="));
    assert_eq!(region_name(Region::Null), "null-page");
}

// ---- trap_memory -------------------------------------------------------------------------------

fn img(off: u64) -> u64 {
    KERNEL_IMAGE_BASE + 0x13_0000 + off
}

#[test]
fn trap_memory_accepts_a_disjoint_bsp_set() {
    let m = TrapMemory::bsp(
        (img(0), 4096),
        (img(0x1000), 64),
        (img(0x2000), 104),
        &[("ist", img(0x4000), 16384)],
    )
    .unwrap();
    assert_eq!(m.len(), 4);
    assert_eq!(count(&m).objects, 4);
}

#[test]
fn trap_memory_rejects_malformed_objects() {
    let mut m = TrapMemory::new();
    assert_eq!(m.add("empty", img(0), 0), Err(Error::BadObject));
    assert_eq!(m.add("misaligned", img(4), 64), Err(Error::BadObject));
    assert_eq!(m.add("wrap", u64::MAX - 7, 64), Err(Error::BadObject));
    assert_eq!(m.add("low", 0x10_0000, 64), Err(Error::OutsideImage));
    assert_eq!(
        m.add("past-window", KERNEL_IMAGE_BASE + (16 << 20), 64),
        Err(Error::OutsideImage)
    );
    m.add("a", img(0), 128).unwrap();
    assert_eq!(m.add("overlap", img(64), 128), Err(Error::Overlap));
    m.add("adjacent", img(128), 128).unwrap();
}

#[test]
fn trap_memory_is_bounded() {
    let mut m = TrapMemory::new();
    for i in 0..MAX_OBJECTS as u64 {
        m.add("o", img(i * 64), 64).unwrap();
    }
    assert_eq!(
        m.add("one-too-many", img(0x4000), 64),
        Err(Error::BadObject)
    );
}

// ---- live tables -------------------------------------------------------------------------------

type Tables = TableFrames<FakeFrames, 64>;

fn world() -> (ArenaPhys, Tables) {
    (ArenaPhys::new(), TableFrames::new(FakeFrames::new()))
}

fn map_range(
    mem: &mut ArenaPhys,
    t: &mut Tables,
    va: u64,
    pages: u64,
    phys: u64,
    perms: crate::page_perms::Perms,
) {
    with_txn::<_, _, 64, 64, _>(mem, t, |txn| {
        for i in 0..pages {
            map_page(txn, ROOT, va + i * 4096, phys + i * 4096, perms)?;
        }
        Ok(())
    })
    .unwrap();
}

fn leaf_slot(mem: &ArenaPhys, va: u64) -> u64 {
    let mut t = ROOT;
    for level in [3u32, 2, 1] {
        t = mem.read_u64(t + 8 * index(va, level)).unwrap() & ADDR_MASK;
    }
    t + 8 * index(va, 0)
}

fn objects() -> TrapMemory {
    TrapMemory::bsp(
        (img(0), 4096),
        (img(0x1000), 64),
        (img(0x1800), 104),
        &[("ist-a", img(0x4000), 16384)],
    )
    .unwrap()
}

fn map_objects(mem: &mut ArenaPhys, t: &mut Tables) {
    map_range(mem, t, img(0), 1, ARENA_BASE + 0x40_0000, PERMS_DATA);
    map_range(mem, t, img(0x1000), 1, ARENA_BASE + 0x40_1000, PERMS_DATA);
    map_range(mem, t, img(0x4000), 4, ARENA_BASE + 0x41_0000, PERMS_DATA);
}

#[test]
fn live_check_accepts_correctly_mapped_objects() {
    let (mut mem, mut t) = world();
    map_objects(&mut mem, &mut t);
    verify_objects(&mem, ROOT, &objects()).unwrap();
    assert_eq!(count(&objects()).pages, 1 + 1 + 1 + 4);
}

#[test]
fn live_check_detects_a_missing_page_anywhere_in_an_object() {
    let (mut mem, mut t) = world();
    map_objects(&mut mem, &mut t);
    // Remove the third page of the 4-page IST stack.
    let slot = leaf_slot(&mem, img(0x4000) + 2 * 4096);
    mem.poke(slot, 0);
    assert_eq!(
        verify_objects(&mem, ROOT, &objects()),
        Err(Error::NotMapped)
    );
}

#[test]
fn live_check_rejects_user_executable_and_read_only_mappings() {
    let (mut mem, mut t) = world();
    map_objects(&mut mem, &mut t);
    let slot = leaf_slot(&mem, img(0));
    let good = mem.read_u64(slot).unwrap();
    for bad in [good | (1 << 2), good & !(1 << 63), good & !(1 << 1)] {
        mem.poke(slot, bad);
        assert_eq!(
            verify_objects(&mem, ROOT, &objects()),
            Err(Error::BadPermissions),
            "pte {bad:#x}"
        );
    }
    mem.poke(slot, good);
    verify_objects(&mem, ROOT, &objects()).unwrap();
}

#[test]
fn live_check_walks_a_missing_upper_level_as_not_mapped() {
    let (mem, _t) = world();
    assert_eq!(
        verify_objects(&mem, ROOT, &objects()),
        Err(Error::NotMapped)
    );
}

// ---- handlers ----------------------------------------------------------------------------------

fn table(start: u64) -> Vec<u64> {
    (0..VECTORS as u64).map(|i| start + 16 * i).collect()
}

#[test]
fn handler_table_structure_is_validated() {
    let (a, b) = (text(0), text(0x1_0000));
    validate_table(&table(a), a, b).unwrap();
    assert_eq!(
        validate_table(&table(a)[..255], a, b),
        Err(Error::HandlerTable)
    );
    let mut zero = table(a);
    zero[7] = 0;
    assert_eq!(validate_table(&zero, a, b), Err(Error::HandlerTable));
    let mut out = table(a);
    out[200] = b;
    assert_eq!(validate_table(&out, a, b), Err(Error::HandlerOutsideText));
    out[200] = a - 1;
    assert_eq!(validate_table(&out, a, b), Err(Error::HandlerOutsideText));
    assert_eq!(validate_table(&table(a), b, a), Err(Error::HandlerTable));
}

#[test]
fn handler_pages_must_be_executable_and_not_writable() {
    let (mut mem, mut t) = world();
    let tab = table(text(0));
    map_range(
        &mut mem,
        &mut t,
        text(0),
        2,
        ARENA_BASE + 0x50_0000,
        PERMS_TEXT,
    );
    // 256 stubs * 16 bytes = 4096 bytes: one page, checked once.
    assert_eq!(verify_executable(&mem, ROOT, &tab).unwrap(), 1);
    let slot = leaf_slot(&mem, text(0));
    let good = mem.read_u64(slot).unwrap();
    for bad in [good | (1 << 63), good | (1 << 1), good | (1 << 2)] {
        mem.poke(slot, bad);
        assert_eq!(
            verify_executable(&mem, ROOT, &tab),
            Err(Error::BadPermissions)
        );
    }
    mem.poke(slot, 0);
    assert_eq!(verify_executable(&mem, ROOT, &tab), Err(Error::NotMapped));
}

#[test]
fn rodata_mapping_is_not_acceptable_for_handlers() {
    let (mut mem, mut t) = world();
    map_range(
        &mut mem,
        &mut t,
        text(0),
        1,
        ARENA_BASE + 0x50_0000,
        PERMS_RODATA,
    );
    assert_eq!(
        verify_executable(&mem, ROOT, &table(text(0))),
        Err(Error::BadPermissions)
    );
}

// ---- bring-up lifecycle ------------------------------------------------------------------------

#[test]
fn bringup_requires_an_active_kernel_root() {
    assert_eq!(Bringup::begin(false).unwrap_err(), Error::NotActive);
    assert_eq!(Bringup::begin(true).unwrap().phase(), Phase::Idle);
}

#[test]
fn bringup_must_follow_check_load_verify_in_order() {
    let mut b = Bringup::begin(true).unwrap();
    assert_eq!(b.loaded(), Err(Error::BadTransition));
    assert_eq!(b.exception_returned(), Err(Error::BadTransition));
    b.preflight_passed().unwrap();
    assert_eq!(b.preflight_passed(), Err(Error::BadTransition));
    assert_eq!(b.exception_returned(), Err(Error::BadTransition));
    b.loaded().unwrap();
    assert_eq!(b.loaded(), Err(Error::BadTransition));
    b.exception_returned().unwrap();
    assert_eq!(b.phase(), Phase::Verified);
    assert_eq!(b.preflight_passed(), Err(Error::BadTransition));
}

#[test]
fn a_failed_step_leaves_the_phase_unchanged() {
    let mut b = Bringup::begin(true).unwrap();
    assert!(b.loaded().is_err());
    assert_eq!(b.phase(), Phase::Idle);
    b.preflight_passed().unwrap();
    assert!(b.exception_returned().is_err());
    assert_eq!(b.phase(), Phase::Checked);
}

#[test]
fn repeated_diagnosis_is_deterministic() {
    let m = map();
    let input = FaultInput {
        vector: 14,
        error_code: 0x11,
        cr2: segments().data.start().get(),
        rip: segments().data.start().get(),
        rsp: 0,
    };
    let first = diagnose(&m, input).unwrap();
    for _ in 0..1000 {
        assert_eq!(diagnose(&m, input).unwrap(), first);
    }
    assert_eq!(first.cause, Cause::ExecuteNonExecutable(Region::Data));
    assert_eq!(first.rip_region, Region::Data);
}
