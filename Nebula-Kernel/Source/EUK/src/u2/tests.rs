//! U2 host tests: every address-space invariant is checked against real tables built in a fake
//! physical-memory arena, then deliberately corrupted to prove the checks fail closed.
use super::Error;
use super::boot_adapter::KernelFrames;
use super::boot_tables;
use super::cr3::{root_of, validate_root};
use super::direct_map::DirectMap;
use super::guard_pages::verify_unmapped;
use super::kernel_template::*;
use super::layout::*;
use super::mapping_apply::map_page;
use super::mapping_plan::*;
use super::mapping_transaction::{Txn, with_txn};
use super::mock::*;
use super::ranges::*;
use super::segments::{KernelSegments, RawSymbols};
use super::stack_map::{StackInfo, plan_stack};
use super::table_allocator::TableFrames;
use super::table_walk::*;
use super::transition::*;
use super::verification::*;
use crate::frame_alloc::FrameAllocator;
use crate::h2::H2Memory;
use crate::nebula_memory_contract::{FrameAddr, FrameProvider, MemoryError};
use crate::page_perms::Perms;
use crate::range::PhysRange;

const T: usize = 256;
const J: usize = 16;
type Tables = TableFrames<FakeFrames, T>;

fn rw() -> Perms {
    PERMS_DATA
}

struct Built {
    mem: ArenaPhys,
    tables: Tables,
    seg: KernelSegments,
    plan: MappingPlan<64>,
    direct: DirectMap<8>,
    win: IdentityWindow,
    old: u64,
    ks: KernelSpace,
}

fn image() -> PhysRange {
    PhysRange::new(0x10_0000, 0x15_1000).unwrap()
}

/// Bootstrap-like tables: identity + high alias of the first GiB with 2 MiB RWX pages.
fn bootstrap(mem: &mut ArenaPhys, tables: &mut Tables) -> u64 {
    let pml4 = tables.alloc(mem).unwrap();
    let pdpt = tables.alloc(mem).unwrap();
    let pdpt_hi = tables.alloc(mem).unwrap();
    let pd = tables.alloc(mem).unwrap();
    mem.poke(pml4, pdpt | 3);
    mem.poke(pml4 + 511 * 8, pdpt_hi | 3);
    mem.poke(pdpt, pd | 3);
    mem.poke(pdpt_hi + 510 * 8, pd | 3);
    for i in 0..512u64 {
        mem.poke(pd + 8 * i, (i * LARGE_PAGE) | 0x83);
    }
    pml4
}

fn plans(seg: &KernelSegments) -> (MappingPlan<64>, DirectMap<8>) {
    let mut plan = MappingPlan::<64>::new();
    plan_image(&mut plan, seg).unwrap();
    plan_stack(&mut plan, seg).unwrap();
    let mut direct = DirectMap::<8>::new();
    let usable = [
        PhysRange::new(0x1000, 0x9f000).unwrap(),
        PhysRange::new(0x10_0000, 0x40_0000).unwrap(),
    ];
    direct.plan(&mut plan, usable, image()).unwrap();
    (plan, direct)
}

fn setup() -> Built {
    let mut mem = ArenaPhys::new();
    let mut tables: Tables = TableFrames::new(FakeFrames::new()).with_exclusion(image());
    let seg = KernelSegments::from_symbols(&sample_symbols()).unwrap();
    let old = bootstrap(&mut mem, &mut tables);
    let (plan, direct) = plans(&seg);
    let win = IdentityWindow::new(0x40_0000, image()).unwrap();
    let (ks, _) = with_txn::<_, _, T, J, _>(&mut mem, &mut tables, |txn| {
        build_kernel_space(txn, &plan, &win)
    })
    .unwrap();
    Built {
        mem,
        tables,
        seg,
        plan,
        direct,
        win,
        old,
        ks,
    }
}

fn expect<'a>(b: &'a Built) -> Expect<'a, 8> {
    Expect {
        segments: &b.seg,
        direct: &b.direct,
        window: Some(&b.win),
    }
}

fn pte_pa(b: &Built, va: u64) -> u64 {
    // physical address of the leaf entry for `va` (walks manually to the PT)
    let mut t = b.ks.pml4;
    for level in [3u32, 2, 1] {
        t = b.mem.read_u64(t + 8 * index(va, level)).unwrap() & ADDR_MASK;
    }
    t + 8 * index(va, 0)
}

fn cpu(b: &Built) -> CpuSnapshot {
    CpuSnapshot {
        rip: b.seg.text.start().get() + 0x40,
        rsp: b.seg.stack.end().get() - 0x80,
        rflags: 0x2,
        cr3: b.old,
        efer: EFER_NXE | 0x100,
        online_cpus: 1,
    }
}

fn input<'a>(b: &'a Built, cpu: CpuSnapshot) -> TransitionInput<'a> {
    TransitionInput {
        segments: &b.seg,
        stack: StackInfo {
            bottom: b.seg.stack.start().get(),
            top: b.seg.stack.end().get(),
            guard_start: b.seg.guard.start().get(),
        },
        old_root: b.old,
        new_root: b.ks.pml4,
        cpu,
        phys_limit: ARENA_BASE + ARENA_BYTES as u64,
    }
}

// ---- addresses, layout, ranges -------------------------------------------------------------

#[test]
fn canonical_and_half_validation() {
    assert_eq!(
        kernel_span(0x0000_8000_0000_0000, 0x0000_8000_0000_1000),
        Err(Error::NonCanonical)
    );
    assert_eq!(kernel_span(0x1000, 0x2000), Err(Error::NotKernelHalf));
    assert_eq!(
        kernel_span(0xFFFF_8000_0000_0001, 0xFFFF_8000_0000_1000),
        Err(Error::Unaligned)
    );
    assert!(kernel_span(KERNEL_HALF_START, KERNEL_HALF_START + PAGE).is_ok());
    assert_eq!(
        kernel_span(KERNEL_HALF_START + PAGE, KERNEL_HALF_START),
        Err(Error::Inverted)
    );
    assert_eq!(
        kernel_span(KERNEL_HALF_START, KERNEL_HALF_START),
        Err(Error::Empty)
    );
    assert_eq!(
        kernel_span_len(0xFFFF_FFFF_FFFF_F000, 0x2000),
        Err(Error::Overflow)
    );
    assert_eq!(Phys::new(PHYS_LIMIT), Err(Error::PhysTooWide));
    assert!(Phys::new(PHYS_LIMIT - PAGE).unwrap().is_page_aligned());
    assert_eq!(
        Phys::new(PHYS_LIMIT - 1).unwrap().checked_add(1),
        Err(Error::PhysTooWide)
    );
    assert_eq!(phys_span(0x1000, 0x1800), Err(Error::Unaligned));
    assert_eq!(
        phys_span(0x1000, PHYS_LIMIT + PAGE),
        Err(Error::PhysTooWide)
    );
}

#[test]
fn layout_is_valid_ordered_and_slot_disjoint() {
    super::layout::validate().unwrap();
    assert_eq!(pml4_slot(KERNEL_IMAGE_BASE), 511);
    assert_eq!(pml4_slot(DIRECT_MAP_BASE), 272);
    assert!(pml4_slot(KSTACK_AREA_BASE) > 272 && pml4_slot(KSTACK_AREA_BASE) < 511);
    for r in REGIONS.iter() {
        assert!(r.start >= KERNEL_HALF_START, "{}", r.name);
    }
}

#[test]
fn image_conversion_boundaries() {
    assert_eq!(
        image_phys_to_virt(0x10_0000),
        Ok(KERNEL_IMAGE_BASE + 0x10_0000)
    );
    assert_eq!(
        image_phys_to_virt(KERNEL_IMAGE_WINDOW - 1),
        Ok(KERNEL_IMAGE_BASE + KERNEL_IMAGE_WINDOW - 1)
    );
    assert_eq!(
        image_phys_to_virt(KERNEL_IMAGE_WINDOW),
        Err(Error::SegmentOutsideImage)
    );
    assert_eq!(
        image_virt_to_phys(KERNEL_IMAGE_BASE - 1),
        Err(Error::SegmentOutsideImage)
    );
    assert_eq!(
        image_virt_to_phys(KERNEL_IMAGE_BASE + KERNEL_IMAGE_WINDOW),
        Err(Error::SegmentOutsideImage)
    );
    assert_eq!(
        image_virt_to_phys(image_phys_to_virt(0x12_3000).unwrap()),
        Ok(0x12_3000)
    );
}

#[test]
fn direct_map_conversion_is_bounded_by_coverage() {
    let b = setup();
    let d = &b.direct;
    // covered piece: [0x15_1000, 0x40_0000) and [0x1000, 0x9f000)
    assert_eq!(
        d.phys_to_virt(0x20_0000, 8),
        Ok(DIRECT_MAP_BASE + 0x20_0000)
    );
    assert_eq!(
        d.virt_to_phys(DIRECT_MAP_BASE + 0x20_0000, 8),
        Ok(0x20_0000)
    );
    assert_eq!(
        d.phys_to_virt(0x3f_fff8, 8),
        Ok(DIRECT_MAP_BASE + 0x3f_fff8)
    );
    assert_eq!(d.phys_to_virt(0x3f_fff8, 16), Err(Error::PhysUnsafe)); // crosses the end
    assert_eq!(d.phys_to_virt(0x10_0000, 8), Err(Error::PhysUnsafe)); // kernel image excluded
    assert_eq!(d.phys_to_virt(0xa_0000, 8), Err(Error::PhysUnsafe)); // reserved hole
    assert_eq!(d.phys_to_virt(0x20_0000, 0), Err(Error::PhysUnsafe));
    assert_eq!(d.phys_to_virt(u64::MAX - 3, 8), Err(Error::PhysUnsafe));
    assert_eq!(d.phys_to_virt(0, 8), Err(Error::PhysUnsafe)); // page 0 never mapped
    assert_eq!(
        d.virt_to_phys(DIRECT_MAP_BASE - 8, 8),
        Err(Error::NotKernelHalf)
    );
}

#[test]
fn direct_map_never_aliases_the_kernel_image() {
    let b = setup();
    let img = image();
    for m in b.plan.iter().filter(|m| m.tag == Tag::DirectMap) {
        assert!(!m.phys_range.overlaps(&img));
    }
    // And a direct-map request that does overlap is refused by the plan itself.
    let mut plan = MappingPlan::<8>::new();
    plan.deny_alias_of(img).unwrap();
    assert_eq!(
        plan.add(
            DIRECT_MAP_BASE + 0x10_0000,
            PAGE,
            0x10_0000,
            rw(),
            Tag::DirectMap
        ),
        Err(Error::PhysUnsafe)
    );
    assert!(
        plan.add(
            DIRECT_MAP_BASE + 0x20_0000,
            PAGE,
            0x20_0000,
            rw(),
            Tag::DirectMap
        )
        .is_ok()
    );
}

// ---- segments -------------------------------------------------------------------------------

#[test]
fn segments_accept_valid_layout() {
    let s = KernelSegments::from_symbols(&sample_symbols()).unwrap();
    assert_eq!(s.phys_of(s.text.start().get()), Ok(0x11_0000));
    assert_eq!(s.guard.end().get(), s.stack.start().get());
    assert!(s.is_mapped_segment_addr(s.stack.start().get()));
    assert!(!s.is_mapped_segment_addr(s.guard.start().get()));
    assert_eq!(s.stack_top(), KERNEL_IMAGE_BASE + 0x15_1000);
}

#[test]
fn segments_reject_every_malformed_symbol_set() {
    let ok = sample_symbols();
    let f = |g: &dyn Fn(&mut RawSymbols)| {
        let mut s = ok;
        g(&mut s);
        KernelSegments::from_symbols(&s)
    };
    assert_eq!(f(&|s| s.text_start += 1), Err(Error::SegmentUnaligned));
    assert_eq!(f(&|s| s.phys_end += 1), Err(Error::SegmentUnaligned));
    assert_eq!(
        f(&|s| core::mem::swap(&mut s.text_start, &mut s.rodata_start)),
        Err(Error::SegmentOrder)
    );
    assert_eq!(
        f(&|s| s.rodata_start = s.text_start),
        Err(Error::SegmentOrder)
    ); // text/rodata overlap
    assert_eq!(f(&|s| s.text_end = s.text_start), Err(Error::SegmentOrder));
    assert_eq!(f(&|s| s.stack_bottom += PAGE), Err(Error::GuardMissing));
    assert_eq!(
        f(&|s| s.stack_top = s.stack_bottom + PAGE),
        Err(Error::StackTooSmall)
    );
    assert_eq!(
        f(&|s| s.stack_top = KERNEL_IMAGE_BASE + KERNEL_IMAGE_WINDOW + PAGE),
        Err(Error::SegmentOutsideImage)
    );
    assert_eq!(f(&|s| s.text_start = 0x1000), Err(Error::NotKernelHalf));
    assert_eq!(f(&|s| s.phys_start = 0), Err(Error::SegmentPhysMismatch));
    assert_eq!(f(&|s| s.phys_end += PAGE), Err(Error::SegmentPhysMismatch));
    assert_eq!(
        f(&|s| s.phys_start = s.text_start - KERNEL_IMAGE_BASE + PAGE),
        Err(Error::SegmentPhysMismatch)
    );
}

// ---- plan: overlap, overflow, W^X, permissions ---------------------------------------------

#[test]
fn plan_rejects_overlap_but_accepts_adjacent() {
    let mut p = MappingPlan::<8>::new();
    let v = KERNEL_IMAGE_BASE + 0x20_0000;
    p.add(v, 2 * PAGE, 0x20_0000, rw(), Tag::Data).unwrap();
    assert_eq!(
        p.add(v + PAGE, 2 * PAGE, 0x30_0000, rw(), Tag::Data),
        Err(Error::PlanOverlap)
    );
    assert_eq!(
        p.add(v, PAGE, 0x40_0000, rw(), Tag::Data),
        Err(Error::PlanOverlap)
    );
    assert!(
        p.add(v + 2 * PAGE, PAGE, 0x30_0000, rw(), Tag::Data)
            .is_ok()
    );
    assert_eq!(p.len(), 2);
}

#[test]
fn plan_rejects_overflow_alignment_and_bad_physical() {
    let mut p = MappingPlan::<8>::new();
    let v = KERNEL_IMAGE_BASE + 0x20_0000;
    assert_eq!(p.add(v, 0, 0x1000, rw(), Tag::Data), Err(Error::Empty));
    assert_eq!(
        p.add(v, 100, 0x1000, rw(), Tag::Data),
        Err(Error::Unaligned)
    );
    assert_eq!(
        p.add(v, PAGE, 0x1001, rw(), Tag::Data),
        Err(Error::Unaligned)
    );
    assert_eq!(
        p.add(0xFFFF_FFFF_FFFF_F000, 2 * PAGE, 0x1000, rw(), Tag::Data),
        Err(Error::Overflow)
    );
    assert_eq!(
        p.add(v, PAGE, PHYS_LIMIT, rw(), Tag::Data),
        Err(Error::PhysTooWide)
    );
    assert_eq!(
        p.add(v, 2 * PAGE, u64::MAX - PAGE + 1, rw(), Tag::Data),
        Err(Error::Overflow)
    );
    assert_eq!(
        p.add(0x0000_8000_0000_0000, PAGE, 0x1000, rw(), Tag::Data),
        Err(Error::NonCanonical)
    );
    assert_eq!(
        p.add(0x40_0000, PAGE, 0x1000, rw(), Tag::Data),
        Err(Error::UserHalf)
    );
    assert_eq!(p.len(), 0);
}

#[test]
fn plan_enforces_wx_user_and_read_rules() {
    let mut p = MappingPlan::<8>::new();
    let v = KERNEL_IMAGE_BASE + 0x20_0000;
    let wx = Perms {
        read: true,
        write: true,
        execute: true,
        user: false,
    };
    assert_eq!(
        p.add(v, PAGE, 0x1000, wx, Tag::Data),
        Err(Error::WriteExecute)
    );
    let user = Perms {
        read: true,
        write: false,
        execute: false,
        user: true,
    };
    assert_eq!(
        p.add(v, PAGE, 0x1000, user, Tag::Data),
        Err(Error::UserPermission)
    );
    let none = Perms {
        read: false,
        write: false,
        execute: false,
        user: false,
    };
    assert_eq!(p.add(v, PAGE, 0x1000, none, Tag::Data), Err(Error::NoRead));
    assert!(p.add(v, PAGE, 0x1000, PERMS_TEXT, Tag::Text).is_ok());
}

#[test]
fn text_rodata_data_permissions_are_separated_in_real_tables() {
    let b = setup();
    let s = &b.seg;
    let t = translate(&b.mem, b.ks.pml4, s.text.start().get() + 8).unwrap();
    assert!(t.executable() && !t.writable && !t.user);
    assert_eq!(t.phys, 0x11_0008);
    let r = translate(&b.mem, b.ks.pml4, s.rodata.start().get()).unwrap();
    assert!(!r.executable() && !r.writable && !r.user);
    let d = translate(&b.mem, b.ks.pml4, s.data.start().get()).unwrap();
    assert!(!d.executable() && d.writable && !d.user);
    let k = translate(&b.mem, b.ks.pml4, s.stack.end().get() - 8).unwrap();
    assert!(!k.executable() && k.writable && !k.user);
    let rep = verify_kernel_space(&b.mem, b.ks.pml4, &expect(&b)).unwrap();
    assert_eq!(
        (
            rep.text_pages,
            rep.rodata_pages,
            rep.data_pages,
            rep.stack_pages,
            rep.guard_pages
        ),
        (16, 16, 16, 16, 1)
    );
    assert!(rep.upper_leaves > 64 && rep.window_leaves > 0);
}

// ---- guard pages ---------------------------------------------------------------------------

#[test]
fn guard_page_is_unmapped_and_cannot_be_overmapped() {
    let b = setup();
    let g = b.seg.guard.start().get();
    assert_eq!(translate(&b.mem, b.ks.pml4, g), Err(Error::NotMapped));
    assert_eq!(
        translate(&b.mem, b.ks.pml4, g + PAGE).unwrap().phys,
        0x14_1000
    ); // stack right above
    assert_eq!(verify_unmapped(&b.mem, b.ks.pml4, b.plan.guards()), Ok(1));
    // Plan level: a mapping over the guard is refused, and a guard over a mapping is too.
    let mut p = b.plan_clone_for_guard();
    assert_eq!(
        p.add(g, PAGE, 0x14_0000, rw(), Tag::Data),
        Err(Error::GuardViolation)
    );
    let mut q = MappingPlan::<8>::new();
    q.add(g, PAGE, 0x14_0000, rw(), Tag::Data).unwrap();
    assert_eq!(q.add_guard(b.seg.guard), Err(Error::GuardViolation));
}

impl Built {
    fn plan_clone_for_guard(&self) -> MappingPlan<8> {
        let mut p = MappingPlan::<8>::new();
        p.add_guard(self.seg.guard).unwrap();
        p
    }
}

#[test]
fn mapped_guard_is_detected() {
    let mut b = setup();
    let g = b.seg.guard.start().get();
    // Install a mapping for the guard page behind the plan's back.
    let (_, _) = with_txn::<_, _, T, J, _>(&mut b.mem, &mut b.tables, |txn| {
        map_page(txn, b.ks.pml4, g, 0x14_0000, rw())
    })
    .unwrap();
    assert_eq!(
        verify_unmapped(&b.mem, b.ks.pml4, b.plan.guards()),
        Err(Error::GuardMapped)
    );
    assert_eq!(
        verify_kernel_space(&b.mem, b.ks.pml4, &expect(&b)).unwrap_err(),
        Error::GuardMapped
    );
}

// ---- tables, ownership, walking ------------------------------------------------------------

#[test]
fn table_frames_record_validate_and_return_frames() {
    let mut mem = ArenaPhys::new();
    let mut t: Tables = TableFrames::new(FakeFrames::new())
        .with_exclusion(PhysRange::new(ARENA_BASE + 0x70_0000, ARENA_BASE + 0x70_1000).unwrap());
    let a = t.alloc(&mut mem).unwrap();
    assert!(t.owns(a) && t.len() == 1);
    assert_eq!(mem.read_u64(a), Ok(0));
    // dirty frame comes back zeroed
    t.truncate_to(0).unwrap();
    mem.poke(a, 0xdead);
    t.allocator_mut().inject = Some(a); // the allocator reuses a dirty frame
    let again = t.alloc(&mut mem).unwrap();
    assert_eq!(again, a);
    assert_eq!(mem.read_u64(again), Ok(0));
    // allocator misbehaviour is caught and the frame is not recorded
    t.allocator_mut().inject = Some(ARENA_BASE + 0x70_0000);
    assert_eq!(t.alloc(&mut mem), Err(Error::PhysUnsafe));
    t.allocator_mut().inject = Some(ARENA_BASE + 0x80_1);
    assert_eq!(t.alloc(&mut mem), Err(Error::Unaligned));
    t.allocator_mut().inject = Some(again);
    assert_eq!(t.alloc(&mut mem), Err(Error::TableCorrupt)); // handed out twice
    assert_eq!(t.len(), 1);
    t.release_all().unwrap();
    assert_eq!(t.len(), 0);
}

#[test]
fn table_frames_preserve_ownership_after_failed_free() {
    let mut mem = ArenaPhys::new();
    let mut t: Tables = TableFrames::new(FakeFrames::new());
    let a = t.alloc(&mut mem).unwrap();
    let b = t.alloc(&mut mem).unwrap();

    t.allocator_mut().fail_free_once = Some(b);
    assert_eq!(t.truncate_to(0), Err(Error::TableCorrupt));

    // Failed frees must remain tracked and allocated for a safe retry.
    assert_eq!(t.len(), 2);
    assert!(t.owns(a) && t.owns(b));
    assert!(t.allocator_mut().live.contains(&a));
    assert!(t.allocator_mut().live.contains(&b));

    assert_eq!(t.truncate_to(0), Ok(()));
    assert_eq!(t.len(), 0);
    assert!(!t.allocator_mut().live.contains(&a));
    assert!(!t.allocator_mut().live.contains(&b));
    assert_eq!(t.truncate_to(1), Err(Error::TableCorrupt));
}

#[test]
fn table_frames_report_exhaustion() {
    let mut mem = ArenaPhys::new();
    let mut t: TableFrames<FakeFrames, 2> = TableFrames::new(FakeFrames::new());
    t.alloc(&mut mem).unwrap();
    t.alloc(&mut mem).unwrap();
    assert_eq!(t.alloc(&mut mem), Err(Error::OutOfFrames));
    let mut t2: Tables = TableFrames::new({
        let mut f = FakeFrames::new();
        f.fail_after = Some(0);
        f
    });
    assert_eq!(t2.alloc(&mut mem), Err(Error::OutOfFrames));
}

#[test]
fn walk_translates_and_rejects_malformed_entries() {
    let mut b = setup();
    let va = b.seg.data.start().get() + 0x10;
    let leaf = translate(&b.mem, b.ks.pml4, va).unwrap();
    assert_eq!(
        (leaf.phys, leaf.page_size, leaf.page_base),
        (0x13_0010, 4096, 0x13_0000)
    );
    assert_eq!(
        translate(&b.mem, b.ks.pml4, 0x0000_8000_0000_0000),
        Err(Error::NonCanonical)
    );
    assert_eq!(
        translate(&b.mem, b.ks.pml4, KERNEL_HALF_START),
        Err(Error::NotMapped)
    );
    assert_eq!(
        translate(&b.mem, b.ks.pml4 + 1, va),
        Err(Error::TableCorrupt)
    );
    assert_eq!(translate(&b.mem, PHYS_LIMIT, va), Err(Error::TableCorrupt));
    // 2 MiB identity-window page
    let w = translate(&b.mem, b.ks.pml4, 0x20_0123).unwrap();
    assert_eq!(
        (w.phys, w.page_size, w.nx, w.writable),
        (0x20_0123, LARGE_PAGE, true, true)
    );
    // reserved bit in a leaf
    let ea = pte_pa(&b, va);
    let e = b.mem.read_u64(ea).unwrap();
    b.mem.poke(ea, e | (1 << 55));
    assert_eq!(translate(&b.mem, b.ks.pml4, va), Err(Error::ReservedBits));
    b.mem.poke(ea, e);
    // 1 GiB page in the PDPT is never accepted
    let pdpt = b.mem.read_u64(b.ks.pml4 + 8 * 511).unwrap() & ADDR_MASK;
    let e3 = b.mem.read_u64(pdpt + 8 * 510).unwrap();
    b.mem.poke(pdpt + 8 * 510, e3 | PS);
    assert_eq!(translate(&b.mem, b.ks.pml4, va), Err(Error::HugePage));
}

#[test]
fn scan_is_bounded_against_corruption() {
    let mut b = setup();
    // Make PML4[300] point at a PDPT whose every entry points at distinct PDs: scan must stop.
    let pdpt = b.tables.alloc(&mut b.mem).unwrap();
    for i in 0..8u64 {
        let pd = b.tables.alloc(&mut b.mem).unwrap();
        b.mem.poke(pdpt + 8 * i, pd | 3);
        for j in 0..512u64 {
            b.mem.poke(pd + 8 * j, 0);
        }
    }
    b.mem.poke(b.ks.pml4 + 8 * 300, pdpt | 3);
    let r = scan_leaves(&b.mem, b.ks.pml4, 256, 512, 1000, |_, _| Ok(()));
    assert_eq!(r, Err(Error::TableCorrupt));
}

// ---- transactions --------------------------------------------------------------------------

#[test]
fn transaction_rolls_back_entries_and_frees_tables_on_frame_exhaustion() {
    let mut mem = ArenaPhys::new();
    let mut tables: Tables = TableFrames::new(FakeFrames::new());
    let root = tables.alloc(&mut mem).unwrap();
    let live_before = tables.allocator_mut().live.len();
    let va = KERNEL_IMAGE_BASE + 0x20_0000;
    // Pre-existing: one mapping.
    with_txn::<_, _, T, J, _>(&mut mem, &mut tables, |t| {
        map_page(t, root, va, 0x20_0000, rw())
    })
    .unwrap();
    let live_mid = tables.allocator_mut().live.len();
    let owned: Vec<u64> = tables.iter().collect();
    let snap = |mem: &ArenaPhys| -> Vec<u64> {
        owned
            .iter()
            .flat_map(|&f| (0..512u64).map(move |i| (f, i)))
            .map(|(f, i)| mem.read_u64(f + 8 * i).unwrap())
            .collect()
    };
    let snapshot = snap(&mem);
    // Second mapping needs 3 new tables (different PML4 slot) but the allocator runs dry after 2.
    let far = DIRECT_MAP_BASE + 0x40_0000;
    let handed = tables.allocator_mut().handed;
    tables.allocator_mut().fail_after = Some(handed + 2);
    let r = with_txn::<_, _, T, J, _>(&mut mem, &mut tables, |t| {
        map_page(t, root, far, 0x30_0000, rw())?;
        Ok(())
    });
    assert_eq!(r.unwrap_err(), Error::OutOfFrames);
    assert_eq!(
        tables.allocator_mut().live.len(),
        live_mid,
        "all frames of the failed txn returned"
    );
    assert!(live_mid > live_before);
    assert!(
        snap(&mem) == snapshot,
        "every surviving table identical to before the failed transaction"
    );
    assert_eq!(translate(&mem, root, va).unwrap().phys, 0x20_0000);
    assert_eq!(translate(&mem, root, far), Err(Error::NotMapped));
}

#[test]
fn transaction_rollback_restores_overwritten_entries_in_existing_tables() {
    let mut mem = ArenaPhys::new();
    let mut tables: Tables = TableFrames::new(FakeFrames::new());
    let root = tables.alloc(&mut mem).unwrap();
    let va = KERNEL_IMAGE_BASE + 0x20_0000;
    with_txn::<_, _, T, J, _>(&mut mem, &mut tables, |t| {
        map_page(t, root, va, 0x20_0000, rw())
    })
    .unwrap();
    let snapshot = mem.bytes.clone();
    let r: Result<((), _), Error> = with_txn::<_, _, T, J, _>(&mut mem, &mut tables, |t| {
        map_page(t, root, va + PAGE, 0x21_0000, rw())?; // writes into the existing PT: journaled
        map_page(t, root, va, 0x22_0000, rw())?; // already mapped
        Ok(())
    });
    assert_eq!(r.unwrap_err(), Error::AlreadyMapped);
    assert!(mem.bytes == snapshot);
}

#[test]
fn transaction_reports_journal_overflow_and_failed_rollback() {
    let mut mem = ArenaPhys::new();
    let mut tables: Tables = TableFrames::new(FakeFrames::new());
    let root = tables.alloc(&mut mem).unwrap();
    let va = KERNEL_IMAGE_BASE + 0x20_0000;
    with_txn::<_, _, T, J, _>(&mut mem, &mut tables, |t| {
        map_page(t, root, va, 0x20_0000, rw())
    })
    .unwrap();
    // Journal capacity 1: the second journaled write overflows and the first is rolled back.
    let snapshot = mem.bytes.clone();
    let r = with_txn::<_, _, T, 1, _>(&mut mem, &mut tables, |t| {
        map_page(t, root, va + PAGE, 0x21_0000, rw())?;
        map_page(t, root, va + 2 * PAGE, 0x22_0000, rw())
    });
    assert_eq!(r.unwrap_err(), Error::JournalFull);
    assert!(mem.bytes == snapshot);
    // A memory that fails every write after N cannot roll back: the severe error is surfaced.
    let writes = mem.writes;
    mem.fail_write_after = Some(writes + 1);
    let r = with_txn::<_, _, T, J, _>(&mut mem, &mut tables, |t| {
        map_page(t, root, va + PAGE, 0x21_0000, rw())?;
        map_page(t, root, va + 2 * PAGE, 0x22_0000, rw())
    });
    assert_eq!(r.unwrap_err(), Error::TableCorrupt);
}

#[test]
fn failed_journal_restore_retains_potentially_referenced_tables() {
    let mut mem = ArenaPhys::new();
    let mut tables: Tables = TableFrames::new(FakeFrames::new());
    let root = tables.alloc(&mut mem).unwrap();
    let before: Vec<u64> = tables.iter().collect();
    let va = DIRECT_MAP_BASE + 0x40_0000;

    // A new mapping writes three intermediate entries and one leaf entry.
    // The fifth write is rollback of the journaled root entry.
    mem.fail_write_at = Some(mem.writes + 5);
    let result = with_txn::<_, _, T, J, _>(&mut mem, &mut tables, |txn| {
        map_page(txn, root, va, 0x30_0000, rw())?;
        map_page(txn, root, va, 0x31_0000, rw())
    });

    assert_eq!(result.unwrap_err(), Error::TableCorrupt);
    assert_eq!(tables.len(), 4);

    let new_tables: Vec<u64> = tables.iter().filter(|pa| !before.contains(pa)).collect();
    assert_eq!(new_tables.len(), 3);

    for pa in &new_tables {
        assert!(tables.owns(*pa));
        assert!(tables.allocator_mut().live.contains(pa));
    }

    let root_entry_pa = root + 8 * ((va >> 39) & 0x1ff);
    let root_entry = mem.read_u64(root_entry_pa).unwrap();
    assert_ne!(root_entry & 1, 0);

    let referenced_table = root_entry & 0x000f_ffff_ffff_f000;
    assert!(new_tables.contains(&referenced_table));
}

#[test]
fn direct_txn_commit_reports_summary() {
    let mut mem = ArenaPhys::new();
    let mut tables: Tables = TableFrames::new(FakeFrames::new());
    let root = tables.alloc(&mut mem).unwrap();
    let mut txn = Txn::<_, _, T, J>::begin(&mut mem, &mut tables);
    map_page(
        &mut txn,
        root,
        KERNEL_IMAGE_BASE + 0x20_0000,
        0x20_0000,
        rw(),
    )
    .unwrap();
    let s = txn.commit();
    assert_eq!(s.tables_allocated, 3);
    assert_eq!(s.journaled_writes, 1); // the PML4 entry (root predates the txn)
}

// ---- kernel template, D5 integration -------------------------------------------------------

#[test]
fn template_has_empty_user_half_and_all_shared_kernel_slots() {
    let b = setup();
    check_template(&b.mem, b.ks.pml4, true).unwrap();
    for slot in [272u64, 286, 511] {
        assert_ne!(
            b.mem.read_u64(b.ks.pml4 + 8 * slot).unwrap() & P,
            0,
            "slot {slot}"
        );
    }
    for slot in 1..256u64 {
        assert_eq!(
            b.mem.read_u64(b.ks.pml4 + 8 * slot).unwrap(),
            0,
            "slot {slot}"
        );
    }
    // Without the window the whole lower half must be empty.
    assert_eq!(
        check_template(&b.mem, b.ks.pml4, false),
        Err(Error::UserHalf)
    );
}

#[test]
fn template_rejects_user_accessible_kernel_slot() {
    let mut b = setup();
    let e = b.mem.read_u64(b.ks.pml4 + 8 * 511).unwrap();
    b.mem.poke(b.ks.pml4 + 8 * 511, e | US);
    assert_eq!(
        check_template(&b.mem, b.ks.pml4, true),
        Err(Error::UserPermission)
    );
    b.mem.poke(b.ks.pml4 + 8 * 511, e);
    b.mem.poke(b.ks.pml4 + 8 * 5, 0x1003);
    assert_eq!(
        check_template(&b.mem, b.ks.pml4, true),
        Err(Error::UserHalf)
    );
}

#[test]
fn d5_address_space_inherits_the_template_and_user_pages_stay_in_the_lower_half() {
    use crate::d5_address_space::{AddressSpace, Perms as UPerms};
    let mut b = setup();
    let mut frames = FakeFrames::new();
    // Frames for the D5 space come from a fresh region of the arena.
    frames.live.clear();
    let mut fr = DisjointFrames {
        inner: frames,
        base: ARENA_BASE + 0x60_0000,
    };
    let mut space = AddressSpace::new(&mut b.mem, &mut fr, b.ks.pml4).unwrap();
    space
        .map_anon(
            &mut b.mem,
            &mut fr,
            0x40_0000,
            4 * PAGE,
            UPerms {
                read: true,
                write: true,
                exec: false,
                user: true,
            },
        )
        .unwrap();
    let mut a = [0u64; 256];
    let mut c = [0u64; 256];
    kernel_half_entries(&b.mem, b.ks.pml4, &mut a).unwrap();
    kernel_half_entries(&b.mem, space.cr3_value(), &mut c).unwrap();
    assert_eq!(a, c, "D5 copied exactly the template's upper half");
    for s in 0..256u64 {
        let e = b.mem.read_u64(space.cr3_value() + 8 * s).unwrap();
        if s != 0 {
            assert_eq!(
                e, 0,
                "no identity window leaked into the user space (slot {s})"
            );
        }
    }
    // The user mapping is user-accessible and lives only below the kernel half.
    let l = translate(&b.mem, space.cr3_value(), 0x40_0000).unwrap();
    assert!(l.user && l.writable);
    let upper = scan_leaves(&b.mem, space.cr3_value(), 256, 512, 1 << 20, |_, l| {
        if l.user {
            Err(Error::UserPermission)
        } else {
            Ok(())
        }
    });
    assert!(upper.is_ok());
    // Kernel text is not reachable through the user space with user permission.
    assert!(
        !translate(&b.mem, space.cr3_value(), b.seg.text.start().get())
            .unwrap()
            .user
    );
}

struct DisjointFrames {
    inner: FakeFrames,
    base: u64,
}

impl FrameProvider for DisjointFrames {
    fn allocate_frame(&mut self) -> Result<FrameAddr, MemoryError> {
        let pa = self.inner.allocate_frame()?.get();
        FrameAddr::new(self.base + (pa - (ARENA_BASE + ARENA_BYTES as u64 / 2)))
    }
    fn release_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        let pa = frame.get();
        let original = pa
            .checked_sub(self.base)
            .and_then(|offset| offset.checked_add(ARENA_BASE + ARENA_BYTES as u64 / 2))
            .ok_or(MemoryError::NotAllocated)?;
        self.inner
            .release_frame(FrameAddr::new(original).map_err(|_| MemoryError::NotAllocated)?)
    }
}

#[test]
fn identity_window_hides_page_zero_and_the_kernel_image() {
    let b = setup();
    assert_eq!(translate(&b.mem, b.ks.pml4, 0), Err(Error::NotMapped));
    assert_eq!(
        translate(&b.mem, b.ks.pml4, 0x10_0000),
        Err(Error::NotMapped)
    );
    assert_eq!(
        translate(&b.mem, b.ks.pml4, 0x15_0000),
        Err(Error::NotMapped)
    );
    assert_eq!(
        translate(&b.mem, b.ks.pml4, 0x15_1000).unwrap().phys,
        0x15_1000
    );
    assert_eq!(
        translate(&b.mem, b.ks.pml4, 0x8_0000).unwrap().phys,
        0x8_0000
    );
    assert_eq!(
        translate(&b.mem, b.ks.pml4, 0x40_0000),
        Err(Error::NotMapped)
    ); // window limit
    assert_eq!(
        IdentityWindow::new(0x40_0001, image()),
        Err(Error::Unaligned)
    );
    assert_eq!(IdentityWindow::new(0, image()), Err(Error::Unaligned));
    assert_eq!(
        IdentityWindow::new(DIRECT_MAP_LIMIT + LARGE_PAGE, image()),
        Err(Error::Unaligned)
    );
}

// ---- boot tables ---------------------------------------------------------------------------

#[test]
fn bootstrap_inspection_reports_and_rejects() {
    let mut b = setup();
    let rep = boot_tables::inspect(&b.mem, b.old, &b.seg).unwrap();
    assert_eq!(rep.huge_2m, 1024); // 512 identity + 512 alias leaves
    assert_eq!(rep.writable_executable, 1024); // bootstrap is RWX by design; reported honestly
    // No high alias.
    let e = b.mem.read_u64(b.old + 8 * 511).unwrap();
    b.mem.poke(b.old + 8 * 511, 0);
    assert_eq!(
        boot_tables::inspect(&b.mem, b.old, &b.seg),
        Err(Error::BootTablesInvalid)
    );
    b.mem.poke(b.old + 8 * 511, e);
    // Alias pointing at the wrong physical memory.
    let pdpt_hi = e & ADDR_MASK;
    let pd = b.mem.read_u64(pdpt_hi + 8 * 510).unwrap() & ADDR_MASK;
    let saved = b.mem.read_u64(pd).unwrap();
    b.mem.poke(pd, (4 * LARGE_PAGE) | 0x83);
    assert_eq!(
        boot_tables::inspect(&b.mem, b.old, &b.seg),
        Err(Error::BootTablesInvalid)
    );
    b.mem.poke(pd, saved);
    assert!(boot_tables::inspect(&b.mem, b.old, &b.seg).is_ok());
}

// ---- CR3 and transition --------------------------------------------------------------------

#[test]
fn invalid_cr3_values_are_rejected() {
    let lim = 1 << 30;
    assert!(validate_root(0x20_0000, lim).is_ok());
    assert_eq!(validate_root(0, lim).unwrap_err(), Error::BadCr3);
    assert_eq!(validate_root(0x20_0001, lim).unwrap_err(), Error::BadCr3);
    assert_eq!(validate_root(0x20_0800, lim).unwrap_err(), Error::BadCr3);
    assert_eq!(validate_root(1 << 63, lim).unwrap_err(), Error::BadCr3);
    assert_eq!(validate_root(lim, lim).unwrap_err(), Error::BadCr3);
    assert_eq!(
        validate_root(lim - PAGE, lim).map(|c| c.raw()),
        Ok(lim - PAGE)
    );
    assert_eq!(root_of(0x20_0fff | (1 << 63)), 0x20_0000);
}

#[test]
fn transition_preconditions_pass_for_a_complete_hierarchy() {
    let b = setup();
    check_preconditions(&b.mem, &input(&b, cpu(&b))).unwrap();
}

#[test]
fn transition_preconditions_fail_closed_one_by_one() {
    let b = setup();
    let c = cpu(&b);
    let check = |c: CpuSnapshot| check_preconditions(&b.mem, &input(&b, c));
    assert_eq!(
        check(CpuSnapshot {
            rflags: c.rflags | RFLAGS_IF,
            ..c
        }),
        Err(Error::InterruptsEnabled)
    );
    assert_eq!(check(CpuSnapshot { efer: 0, ..c }), Err(Error::NoNx));
    assert_eq!(
        check(CpuSnapshot {
            online_cpus: 2,
            ..c
        }),
        Err(Error::Multiprocessor)
    );
    assert_eq!(
        check(CpuSnapshot {
            online_cpus: 0,
            ..c
        }),
        Err(Error::Multiprocessor)
    );
    assert_eq!(
        check(CpuSnapshot {
            cr3: c.cr3 + PAGE,
            ..c
        }),
        Err(Error::ActiveCr3Mismatch)
    );
    assert_eq!(
        check(CpuSnapshot {
            rip: 0x10_0000,
            ..c
        }),
        Err(Error::CodeNotMapped)
    );
    assert_eq!(
        check(CpuSnapshot {
            rip: b.seg.rodata.start().get(),
            ..c
        }),
        Err(Error::CodeNotMapped)
    );
    assert_eq!(
        check(CpuSnapshot {
            rsp: b.seg.guard.start().get() + 8,
            ..c
        }),
        Err(Error::StackNotMapped)
    );
    assert_eq!(
        check(CpuSnapshot {
            rsp: b.seg.stack.end().get() + 8,
            ..c
        }),
        Err(Error::StackNotMapped)
    );
    // new root == old root, invalid, or unreachable
    let mut i = input(&b, c);
    i.new_root = b.old;
    assert_eq!(check_preconditions(&b.mem, &i), Err(Error::BadCr3));
    i.new_root = b.ks.pml4 + 8;
    assert_eq!(check_preconditions(&b.mem, &i), Err(Error::BadCr3));
    i.new_root = 0;
    assert_eq!(check_preconditions(&b.mem, &i), Err(Error::BadCr3));
    i.new_root = PHYS_LIMIT;
    assert_eq!(check_preconditions(&b.mem, &i), Err(Error::BadCr3));
}

#[test]
fn transition_refuses_an_incomplete_or_wrong_new_hierarchy() {
    let mut b = setup();
    let va = b.seg.text.start().get() + 3 * PAGE;
    let ea = pte_pa(&b, va);
    let good = b.mem.read_u64(ea).unwrap();
    // Missing text page.
    b.mem.poke(ea, 0);
    assert_eq!(
        check_preconditions(&b.mem, &input(&b, cpu(&b))),
        Err(Error::CodeNotMapped)
    );
    // Text mapped writable.
    b.mem.poke(ea, good | RW);
    assert_eq!(
        check_preconditions(&b.mem, &input(&b, cpu(&b))),
        Err(Error::CodeNotMapped)
    );
    // Text mapped to the wrong frame.
    b.mem.poke(ea, (good & !ADDR_MASK) | 0x18_0000);
    assert_eq!(
        check_preconditions(&b.mem, &input(&b, cpu(&b))),
        Err(Error::CodeNotMapped)
    );
    b.mem.poke(ea, good);
    // A missing stack page.
    let sa = pte_pa(&b, b.seg.stack.start().get() + PAGE);
    let sgood = b.mem.read_u64(sa).unwrap();
    b.mem.poke(sa, 0);
    assert_eq!(
        check_preconditions(&b.mem, &input(&b, cpu(&b))),
        Err(Error::StackNotMapped)
    );
    b.mem.poke(sa, sgood);
    check_preconditions(&b.mem, &input(&b, cpu(&b))).unwrap();
}

#[test]
fn execute_switches_flushes_verifies_and_commits() {
    let b = setup();
    let mut port = FakeCr3::new(b.old);
    let mut tlb = FakeTlb {
        full: 0,
        fail: false,
    };
    let mut verified = false;
    let r = unsafe {
        execute(&b.mem, &mut port, &mut tlb, &input(&b, cpu(&b)), |m| {
            verified = true;
            verify_kernel_space(m, b.ks.pml4, &expect(&b)).map(|_| ())
        })
    };
    assert_eq!(r, Ok(()));
    assert!(verified);
    assert_eq!(port.writes, vec![b.ks.pml4]);
    assert_eq!(port.value, b.ks.pml4);
    assert_eq!(tlb.full, 1);
}

#[test]
fn execute_never_touches_cr3_when_preconditions_fail() {
    let b = setup();
    let mut port = FakeCr3::new(b.old);
    let mut tlb = FakeTlb {
        full: 0,
        fail: false,
    };
    let bad = CpuSnapshot {
        online_cpus: 2,
        ..cpu(&b)
    };
    let r = unsafe { execute(&b.mem, &mut port, &mut tlb, &input(&b, bad), |_| Ok(())) };
    assert_eq!(r, Err(Error::Multiprocessor));
    assert!(port.writes.is_empty());
    assert_eq!(tlb.full, 0);
}

#[test]
fn execute_restores_the_old_cr3_on_every_post_switch_failure() {
    let b = setup();
    // verifier fails
    let mut port = FakeCr3::new(b.old);
    let mut tlb = FakeTlb {
        full: 0,
        fail: false,
    };
    let r = unsafe {
        execute(&b.mem, &mut port, &mut tlb, &input(&b, cpu(&b)), |_| {
            Err(Error::Mismatch)
        })
    };
    assert_eq!(r, Err(Error::Mismatch));
    assert_eq!(port.writes, vec![b.ks.pml4, b.old]);
    assert_eq!(port.value, b.old);
    // CR3 refuses the value
    let mut port = FakeCr3::new(b.old);
    port.stuck = true;
    let mut tlb = FakeTlb {
        full: 0,
        fail: false,
    };
    let r = unsafe { execute(&b.mem, &mut port, &mut tlb, &input(&b, cpu(&b)), |_| Ok(())) };
    assert_eq!(r, Err(Error::ActiveCr3Mismatch));
    assert_eq!(port.writes, vec![b.ks.pml4, b.old]);
    // TLB flush fails
    let mut port = FakeCr3::new(b.old);
    let mut tlb = FakeTlb {
        full: 0,
        fail: true,
    };
    let r = unsafe { execute(&b.mem, &mut port, &mut tlb, &input(&b, cpu(&b)), |_| Ok(())) };
    assert_eq!(r, Err(Error::TlbFailure));
    assert_eq!(port.value, b.old);
}

// ---- corruption detection ------------------------------------------------------------------

#[test]
fn verification_detects_corrupted_mappings() {
    let mut b = setup();
    let ok = |b: &Built| verify_kernel_space(&b.mem, b.ks.pml4, &expect(b)).map(|_| ());
    ok(&b).unwrap();
    assert_eq!(
        verify_plan(&b.mem, b.ks.pml4, &b.plan).unwrap(),
        b.plan.pages()
    );

    let text = pte_pa(&b, b.seg.text.start().get());
    let t = b.mem.read_u64(text).unwrap();
    b.mem.poke(text, t | RW); // writable text
    assert_eq!(ok(&b), Err(Error::PermissionViolation));
    assert_eq!(
        verify_plan(&b.mem, b.ks.pml4, &b.plan),
        Err(Error::Mismatch)
    );
    b.mem.poke(text, t & !NX); // already exec
    b.mem.poke(text, t);

    let data = pte_pa(&b, b.seg.data.start().get());
    let d = b.mem.read_u64(data).unwrap();
    b.mem.poke(data, d & !NX); // writable + executable data
    assert_eq!(ok(&b), Err(Error::PermissionViolation));
    b.mem.poke(data, d | US); // user-accessible data
    assert_eq!(ok(&b), Err(Error::PermissionViolation));
    b.mem.poke(data, 0); // missing
    assert_eq!(ok(&b), Err(Error::Mismatch));
    assert_eq!(
        verify_plan(&b.mem, b.ks.pml4, &b.plan),
        Err(Error::Mismatch)
    );
    b.mem.poke(data, (d & !ADDR_MASK) | 0x30_0000); // wrong frame
    assert_eq!(ok(&b), Err(Error::Mismatch));
    b.mem.poke(data, d);
    ok(&b).unwrap();

    // Direct-map leaf rewritten to alias the kernel image (writable alias of text).
    let dm = pte_pa(&b, DIRECT_MAP_BASE + 0x20_0000);
    let e = b.mem.read_u64(dm).unwrap();
    b.mem.poke(dm, (e & !ADDR_MASK) | 0x11_0000);
    assert!(matches!(
        ok(&b),
        Err(Error::PhysUnsafe) | Err(Error::PermissionViolation)
    ));
    b.mem.poke(dm, e);
    b.mem.poke(dm, e & !NX); // W+X direct map page
    assert_eq!(ok(&b), Err(Error::WriteExecute));
    b.mem.poke(dm, e);
    ok(&b).unwrap();

    // Anything mapped in the lower half without a window is refused.
    let mut e2 = expect(&b);
    e2.window = None;
    assert_eq!(
        verify_kernel_space(&b.mem, b.ks.pml4, &e2).map(|_| ()),
        Err(Error::UserHalf)
    );
}

#[test]
fn window_leaf_that_exposes_the_image_or_is_user_is_rejected() {
    let mut b = setup();
    // Map the image's first page into the identity window as writable.
    let (_, _) = with_txn::<_, _, T, J, _>(&mut b.mem, &mut b.tables, |t| {
        map_page(t, b.ks.pml4, 0x10_0000, 0x10_0000, rw())
    })
    .unwrap();
    assert_eq!(
        verify_kernel_space(&b.mem, b.ks.pml4, &expect(&b)).map(|_| ()),
        Err(Error::Mismatch)
    );
}

// ---- reusing the real frame allocator ------------------------------------------------------

#[test]
fn kernel_frames_serve_many_tables_from_few_allocator_records() {
    let mut fa = FrameAllocator::<4, 4>::new();
    fa.add_range(crate::frame_alloc::FrameRange::new(0x100_0000, 1024).unwrap())
        .unwrap();
    let before = fa.free_pages();

    let mut ownership = H2Memory::<4, 4, 8>::new(&mut fa);
    let mut kf = KernelFrames::new(&mut ownership);

    let mut got = Vec::new();
    for _ in 0..200 {
        got.push(kf.allocate_frame().unwrap().get());
    }

    assert_eq!(kf.chunk_count(), 4);
    got.sort_unstable();
    got.dedup();
    assert_eq!(got.len(), 200, "no frame handed out twice");

    let f = got[7];
    kf.release_frame(FrameAddr::new(f).unwrap()).unwrap();
    assert_eq!(
        kf.release_frame(FrameAddr::new(f).unwrap()),
        Err(MemoryError::NotAllocated)
    );
    assert_eq!(
        kf.release_frame(FrameAddr::new(0x5000).unwrap()),
        Err(MemoryError::NotAllocated)
    );
    assert_eq!(FrameAddr::new(f + 1), Err(MemoryError::Misaligned));
    assert_eq!(kf.allocate_frame().unwrap().get(), f);

    kf.release_all().unwrap();
    drop(kf);
    ownership.shutdown().unwrap();
    drop(ownership);

    assert_eq!(
        fa.free_pages(),
        before,
        "every chunk returned to the one allocator"
    );
    fa.check_invariants().unwrap();
}

#[test]
fn kernel_frames_fail_cleanly_when_memory_runs_out() {
    let mut fa = FrameAllocator::<4, 4>::new();
    fa.add_range(crate::frame_alloc::FrameRange::new(0x100_0000, 3).unwrap())
        .unwrap();

    let mut ownership = H2Memory::<4, 4, 8>::new(&mut fa);
    let mut kf = KernelFrames::new(&mut ownership);

    // A 64-page chunk is unavailable, so single-page chunks are used until memory is gone.
    assert!(kf.allocate_frame().is_ok());
    assert!(kf.allocate_frame().is_ok());
    assert!(kf.allocate_frame().is_ok());
    assert_eq!(kf.allocate_frame(), Err(MemoryError::OutOfFrames));

    kf.release_all().unwrap();
    drop(kf);
    ownership.shutdown().unwrap();
    drop(ownership);

    assert_eq!(fa.free_pages(), 3);
}
