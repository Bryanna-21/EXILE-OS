//! Mission F3 hardware-backed, INACTIVE address-space self-test engine.
//!
//! The engine drives a real `FrameAllocator`, the real `AllocatorFrameSource`
//! lease adapter, the real `MappedWindowBackend` (volatile access to real memory
//! through a checked physical window) and the real `PageTableVm`. It builds a
//! complete address space, operates it, audits it, injects failures, and tears it
//! down, verifying after every stage that the allocator holds exactly the frames
//! it should.
//!
//! It NEVER loads a root into CR3 and executes no invalidation instruction: the
//! TLB dependency is `InactiveRootTlb`, which only records. Nothing here changes
//! the active bootstrap page tables.
//!
//! The same engine is used by the host tests (over a host heap window: model-level
//! evidence only) and by the opt-in kernel self-test (`src/vm_selftest.rs`: real
//! frames and the real identity window, evidence only if actually run under QEMU).
//!
//! On failure the engine stops at the first violated check and returns it; it does
//! not try to hide a leak by cleaning up after a failed check.
use super::super::{
    frame_source::AllocatorFrameSource,
    protect::AccessRequest,
    space::{MapOwnership, PageTableVm, VmConfig, VmError, VmHealth},
    translate::Translation,
};
use super::{
    fault_inject::{InjectBackend, InjectFrames, InjectTlb},
    fault_sweep,
    hardware::MappedWindowBackend,
    inactive_tlb::InactiveRootTlb,
    mapped_window::{MappedPhysicalWindow, WindowError},
};
use crate::frame_alloc::FrameAllocator;
use crate::page_perms::Perms;
use core::ptr;

/// Pending-invalidation slots in the deferred queue.
pub(super) const TLB_SLOTS: usize = 64;
/// Smallest mapping capacity at which the 2 MiB -> 512 x 4 KiB split stage runs.
pub const SPLIT_MIN_MAPPINGS: usize = 513;

pub(super) const PAGE: u64 = 4096;
pub(super) const HUGE: u64 = 2 * 1024 * 1024;
pub(super) const PHYS_MASK: u64 = 0x000f_ffff_ffff_f000;
// Distinct, non-overlapping test addresses. User addresses live under PML4[0],
// kernel addresses under PML4[256], so user and kernel never share a table.
pub(super) const U4K: u64 = 0x0020_3000;
pub(super) const U2M: u64 = 0x4000_0000;
pub(super) const U_OWNED: u64 = 0x5000_0000;
pub(super) const U_GUARD: u64 = 0x7000_0000;
pub(super) const U_SPARE: u64 = 0x0060_0000;
pub(super) const KX: u64 = 0xffff_8000_0010_0000;
// Borrowed physical targets are never dereferenced. They are deliberately placed
// ABOVE the identity window (>= 2 GiB, below the 2^36 ceiling) so they can never
// coincide with a frame the allocator hands out as a table or data frame, and
// because mapping a leaf onto one of the VM's own table frames is refused.
pub(super) const P4K: u64 = 0x8000_0000;
pub(super) const P2M: u64 = 0x4000_0000;
pub(super) const PKX: u64 = 0x8020_0000;

/// A physical window that is permanently mapped at a known virtual address.
///
/// The engine also reads raw memory through it (independently of the backend) so a
/// software page walk can cross-check the VM's own translation.
pub struct Window {
    physical_start: u64,
    length: u64,
    virtual_start: *mut u8,
}

impl Window {
    /// # Safety
    /// `virtual_start..virtual_start+length` must be valid, writable, exclusively
    /// owned by the caller for the duration of `run`, and mapped so that it
    /// corresponds exactly to `physical_start..physical_start+length` (the contract
    /// of `MappedPhysicalWindow::new`). Page-aligned.
    pub const unsafe fn new(physical_start: u64, length: u64, virtual_start: *mut u8) -> Self {
        Self {
            physical_start,
            length,
            virtual_start,
        }
    }

    pub(super) fn mapped(&self) -> Result<MappedPhysicalWindow, WindowError> {
        // SAFETY: forwarded from the contract of `Window::new`.
        unsafe { MappedPhysicalWindow::new(self.physical_start, self.length, self.virtual_start) }
    }

    pub(super) fn page_ptr(&self, physical: u64) -> Option<*mut u64> {
        if physical & (PAGE - 1) != 0 || physical < self.physical_start {
            return None;
        }
        let end = physical.checked_add(PAGE)?;
        if end > self.physical_start.checked_add(self.length)? {
            return None;
        }
        let offset = usize::try_from(physical - self.physical_start).ok()?;
        // SAFETY: `offset + PAGE` is inside the window (checked above), which the
        // `Window::new` contract makes a valid mapping.
        Some(unsafe { self.virtual_start.add(offset) }.cast::<u64>())
    }

    /// Independent volatile read of entry `index` of the table at `physical`.
    pub(super) fn raw_entry(&self, physical: u64, index: usize) -> Option<u64> {
        if index >= 512 {
            return None;
        }
        let page = self.page_ptr(physical)?;
        // SAFETY: `page_ptr` bounds the page inside the window; `index < 512`.
        Some(unsafe { ptr::read_volatile(page.add(index)) })
    }

    /// Software four-level walk that does not use the backend or the VM.
    pub(super) fn raw_walk(&self, root: u64, v: u64) -> Option<RawLeaf> {
        let idx = |shift: u32| ((v >> shift) & 0x1ff) as usize;
        let mut table = root;
        for (depth, shift) in [39u32, 30, 21, 12].into_iter().enumerate() {
            let e = self.raw_entry(table, idx(shift))?;
            if e & 1 == 0 {
                return None;
            }
            match depth {
                0 if e & 0x80 != 0 => return None, // PS at PML4 is reserved
                1 if e & 0x80 != 0 => return None, // 1 GiB pages are not produced
                2 if e & 0x80 != 0 => {
                    return Some(RawLeaf {
                        physical: (e & PHYS_MASK & !(HUGE - 1)) | (v & (HUGE - 1)),
                        size: HUGE,
                        entry: e,
                    });
                }
                3 => {
                    return Some(RawLeaf {
                        physical: (e & PHYS_MASK) | (v & (PAGE - 1)),
                        size: PAGE,
                        entry: e,
                    });
                }
                _ => table = e & PHYS_MASK,
            }
        }
        None
    }

    /// Fill a whole data frame with `byte` and read it back; true when every word
    /// matches. Only used on frames the VM owns as data.
    pub(super) fn fill_and_verify(&self, physical: u64, byte: u8) -> bool {
        let Some(page) = self.page_ptr(physical) else {
            return false;
        };
        let word = u64::from_ne_bytes([byte; 8]);
        for i in 0..512 {
            // SAFETY: inside the window; the frame is exclusively owned by the VM
            // as a data frame, so no page table lives here.
            unsafe { ptr::write_volatile(page.add(i), word) };
        }
        (0..512).all(|i| {
            // SAFETY: as above.
            unsafe { ptr::read_volatile(page.add(i)) == word }
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct RawLeaf {
    pub(super) physical: u64,
    pub(super) size: u64,
    pub(super) entry: u64,
}

pub(super) const fn bit(e: u64, n: u32) -> bool {
    (e >> n) & 1 != 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    CreateFailures,
    Root,
    Map4k,
    Map2m,
    Split,
    Unmap,
    Policy,
    Protect,
    OwnedFrames,
    Teardown,
    Injected,
    Sweep,
}

impl Stage {
    pub const fn name(self) -> &'static str {
        match self {
            Stage::CreateFailures => "create-failures",
            Stage::Root => "root",
            Stage::Map4k => "map-4k",
            Stage::Map2m => "map-2m",
            Stage::Split => "split",
            Stage::Unmap => "unmap",
            Stage::Policy => "policy",
            Stage::Protect => "protect",
            Stage::OwnedFrames => "owned-frames",
            Stage::Teardown => "teardown",
            Stage::Injected => "injected-failures",
            Stage::Sweep => "fault-sweep",
        }
    }
}

/// The first violated check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    pub stage: Stage,
    pub check: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    /// Individual checks that passed.
    pub checks: u32,
    pub stages: u8,
    pub split_ran: bool,
    pub peak_tables: usize,
    pub injected_scenarios: u8,
    /// Frames the allocator held before and after the whole run (must be equal).
    pub baseline_pages: u64,
    pub final_pages: u64,
    /// Page invalidations the inactive root recorded (none were executed).
    pub deferred_full_flushes_seen: bool,
    /// Fault-sweep injection points exercised and workload runs executed.
    pub sweep_points: u32,
    pub sweep_runs: u32,
}

pub(super) type Src<'a, const R: usize, const A: usize, const K: usize> =
    InjectFrames<AllocatorFrameSource<'a, R, A, K>>;
pub(super) type Mem<const K: usize> = InjectBackend<MappedWindowBackend<K>>;
pub(super) type Tlb = InjectTlb<InactiveRootTlb<TLB_SLOTS>>;
pub(super) type Vm<'a, const R: usize, const A: usize, const K: usize, const M: usize> =
    PageTableVm<Src<'a, R, A, K>, Mem<K>, Tlb, K, M>;

pub(super) struct Ctx {
    pub(super) checks: u32,
    pub(super) stage: Stage,
}

impl Ctx {
    pub(super) fn ok(&mut self, cond: bool, check: &'static str) -> Result<(), Failure> {
        if cond {
            self.checks += 1;
            Ok(())
        } else {
            Err(Failure {
                stage: self.stage,
                check,
            })
        }
    }
    pub(super) fn eq<T: PartialEq>(
        &mut self,
        a: T,
        b: T,
        check: &'static str,
    ) -> Result<(), Failure> {
        self.ok(a == b, check)
    }
}

pub(super) fn rw(user: bool) -> Perms {
    Perms {
        read: true,
        write: true,
        execute: false,
        user,
    }
}
pub(super) fn rx(user: bool) -> Perms {
    Perms {
        read: true,
        write: false,
        execute: true,
        user,
    }
}
pub(super) fn ro(user: bool) -> Perms {
    Perms {
        read: true,
        write: false,
        execute: false,
        user,
    }
}

pub(super) fn parts<'a, const R: usize, const A: usize, const K: usize>(
    allocator: &'a mut FrameAllocator<R, A>,
    window: &Window,
    ctx: &mut Ctx,
) -> Result<(Src<'a, R, A, K>, Mem<K>, Tlb), Failure> {
    let mapped = window.mapped();
    ctx.ok(mapped.is_ok(), "physical window is valid")?;
    let Ok(mapped) = mapped else { unreachable!() };
    // SAFETY: the window satisfies `MappedPhysicalWindow::new`'s contract through
    // `Window::new`'s contract.
    let backend = unsafe { MappedWindowBackend::<K>::new(mapped) };
    Ok((
        InjectFrames::new(AllocatorFrameSource::new(allocator)),
        InjectBackend::new(backend),
        InjectTlb::new(InactiveRootTlb::new()),
    ))
}

/// Run the whole self-test. `K` is the table/frame-lease capacity and `M` the
/// mapping capacity. The split stage runs only when `M >= SPLIT_MIN_MAPPINGS`.
///
/// The allocator must contain at least ~16 free frames inside the window.
pub fn run<const R: usize, const A: usize, const K: usize, const M: usize>(
    allocator: &mut FrameAllocator<R, A>,
    window: &Window,
    cfg: VmConfig,
    sweep_stride: usize,
    progress: &mut dyn FnMut(Stage),
) -> Result<Report, Failure> {
    let mut ctx = Ctx {
        checks: 0,
        stage: Stage::CreateFailures,
    };
    let baseline = allocator.allocated_pages();
    let mut stages = 0u8;
    let mut peak = 0usize;
    let mut flush_seen = false;
    let split_ran = M >= SPLIT_MIN_MAPPINGS;

    root_policy_lifecycle(&mut ctx)?;
    create_failures::<R, A, K, M>(allocator, window, cfg, baseline, &mut ctx)?;
    stages += 1;
    progress(Stage::CreateFailures);

    main_lifecycle::<R, A, K, M>(
        allocator,
        window,
        cfg,
        baseline,
        &mut ctx,
        &mut stages,
        &mut peak,
        &mut flush_seen,
        progress,
    )?;

    ctx.stage = Stage::Injected;
    let scenarios = injected::<R, A, K, M>(allocator, window, cfg, baseline, &mut ctx)?;
    stages += 1;
    progress(Stage::Injected);

    let mut last = fault_sweep::SweepPoint::none();
    let sweep = fault_sweep::run::<R, A, K, M>(
        allocator,
        window,
        cfg,
        baseline,
        &mut ctx,
        sweep_stride,
        &mut last,
    )?;
    stages += 1;
    progress(Stage::Sweep);

    let final_pages = allocator.allocated_pages();
    ctx.ok(final_pages == baseline, "allocator back to baseline at end")?;
    ctx.ok(allocator.audit().is_ok(), "allocator audit passes at end")?;
    Ok(Report {
        checks: ctx.checks,
        stages,
        split_ran,
        peak_tables: peak,
        injected_scenarios: scenarios,
        baseline_pages: baseline,
        final_pages,
        deferred_full_flushes_seen: flush_seen,
        sweep_points: sweep.points,
        sweep_runs: sweep.runs,
    })
}

/// The root every stage below builds is an INACTIVE root. The pure lifecycle policy
/// must walk constructed -> prepared -> retired, must refuse activation at every
/// point, and must refuse to resurrect a retired root. No hardware is touched.
fn root_policy_lifecycle(ctx: &mut Ctx) -> Result<(), Failure> {
    use super::root_policy::{RootLifecycle, RootPolicy, RootPolicyError};
    ctx.stage = Stage::Root;
    let mut policy = RootPolicy::new();
    ctx.ok(
        policy.state() == RootLifecycle::ConstructedInactive,
        "a new root starts constructed-inactive",
    )?;
    ctx.ok(
        policy.request_activation() == Err(RootPolicyError::ActivationForbidden),
        "activation refused when constructed",
    )?;
    ctx.ok(
        policy.mark_prepared().is_ok(),
        "root can be marked prepared",
    )?;
    ctx.ok(
        policy.mark_prepared().is_ok() && policy.state() == RootLifecycle::PreparedInactive,
        "mark_prepared is idempotent",
    )?;
    ctx.ok(
        policy.request_activation() == Err(RootPolicyError::ActivationForbidden),
        "activation refused when prepared",
    )?;
    ctx.ok(policy.retire().is_ok(), "root can be retired")?;
    ctx.ok(
        policy.state() == RootLifecycle::RetiredInactive
            && policy.retire() == Err(RootPolicyError::AlreadyRetired)
            && policy.mark_prepared() == Err(RootPolicyError::AlreadyRetired),
        "a retired root cannot be retired again or re-prepared",
    )?;
    ctx.ok(
        policy.request_activation() == Err(RootPolicyError::ActivationForbidden),
        "activation refused when retired",
    )
}

pub(super) fn expect_allocator_baseline<const R: usize, const A: usize>(
    allocator: &FrameAllocator<R, A>,
    baseline: u64,
    ctx: &mut Ctx,
    check: &'static str,
) -> Result<(), Failure> {
    ctx.eq(allocator.allocated_pages(), baseline, check)?;
    ctx.ok(allocator.audit().is_ok(), "allocator audit")
}

fn create_failures<const R: usize, const A: usize, const K: usize, const M: usize>(
    allocator: &mut FrameAllocator<R, A>,
    window: &Window,
    cfg: VmConfig,
    baseline: u64,
    ctx: &mut Ctx,
) -> Result<(), Failure> {
    ctx.stage = Stage::CreateFailures;
    // C1: the root frame cannot be allocated.
    {
        let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
        frames.fail_allocate.arm(0, 1);
        let r = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg);
        ctx.ok(r.is_err(), "root allocation failure is reported")?;
        if let Err(e) = r {
            ctx.eq(e.pending_cleanup_count(), 0, "no cleanup owed (C1)")?;
            ctx.eq(e.live_table_count(), 0, "no table survives (C1)")?;
        }
    }
    expect_allocator_baseline(allocator, baseline, ctx, "frames returned after C1")?;
    // C2: backend registration fails, and the frame release fails once.
    {
        let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
        backend.fail_register.arm(0, 1);
        frames.fail_release.arm(0, 1);
        let r = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg);
        ctx.ok(r.is_err(), "root registration failure is reported")?;
        if let Err(mut e) = r {
            ctx.eq(
                e.pending_cleanup_count(),
                1,
                "failed release stays recorded as an obligation (C2)",
            )?;
            ctx.ok(
                e.retry_cleanup().is_ok(),
                "retry completes the cleanup (C2)",
            )?;
            ctx.eq(e.pending_cleanup_count(), 0, "obligation discharged (C2)")?;
        }
    }
    expect_allocator_baseline(allocator, baseline, ctx, "frames returned after C2")?;
    // C3: the frame lease is rejected by validation.
    {
        let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
        frames.reject_validate.arm(0, 1);
        let r = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg);
        ctx.ok(r.is_err(), "rejected lease is reported (C3)")?;
        if let Err(e) = r {
            ctx.eq(e.pending_cleanup_count(), 0, "no obligation left (C3)")?;
        }
    }
    expect_allocator_baseline(allocator, baseline, ctx, "frames returned after C3")
}

#[allow(clippy::too_many_arguments)]
fn main_lifecycle<const R: usize, const A: usize, const K: usize, const M: usize>(
    allocator: &mut FrameAllocator<R, A>,
    window: &Window,
    cfg: VmConfig,
    baseline: u64,
    ctx: &mut Ctx,
    stages: &mut u8,
    peak: &mut usize,
    flush_seen: &mut bool,
    progress: &mut dyn FnMut(Stage),
) -> Result<(), Failure> {
    {
        let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
        ctx.stage = Stage::Root;
        let created = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg);
        ctx.ok(created.is_ok(), "address space is created")?;
        let Ok(mut vm) = created else { unreachable!() };
        let root = vm.root_physical();

        // ---- Root -----------------------------------------------------------
        ctx.eq(vm.health(), VmHealth::Healthy, "new VM is healthy")?;
        ctx.ok(
            root & (PAGE - 1) == 0 && root != 0,
            "root is a real aligned frame",
        )?;
        ctx.ok(
            window.page_ptr(root).is_some(),
            "root frame lies inside the window",
        )?;
        ctx.eq(
            vm.store.frames().inner().live(),
            1,
            "exactly one frame leased",
        )?;
        ctx.ok(
            (0..512).all(|i| window.raw_entry(root, i) == Some(0)),
            "all 512 root entries are zero when published",
        )?;
        ctx.eq(
            vm.backend().inner().registered_count(),
            1,
            "root registered",
        )?;
        let a = vm.audit();
        ctx.ok(
            a.is_ok_and(|r| (r.tables, r.leaves_4k, r.leaves_2m) == (1, 0, 0)),
            "empty address space audits clean",
        )?;
        ctx.ok(vm.translate(U4K).is_err(), "nothing is mapped yet")?;
        *stages += 1;
        progress(Stage::Root);

        // ---- 4 KiB map / translate -----------------------------------------
        ctx.stage = Stage::Map4k;
        ctx.ok(
            vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed)
                .is_ok(),
            "map 4 KiB user rw",
        )?;
        let t: Result<Translation, VmError> = vm.translate(U4K + 0x123);
        ctx.ok(
            t.is_ok_and(|t| {
                t.physical == P4K + 0x123 && t.page_size == PAGE && t.permissions == rw(true)
            }),
            "translate 4 KiB keeps offset, size and permissions",
        )?;
        let raw = window.raw_walk(root, U4K + 0x123);
        ctx.ok(
            raw.is_some_and(|l| {
                l.physical == P4K + 0x123
                    && l.size == PAGE
                    && bit(l.entry, 1)
                    && bit(l.entry, 2)
                    && bit(l.entry, 63)
            }),
            "independent walk agrees (writable, user, NX)",
        )?;
        ctx.eq(vm.store.live(), 4, "root + PDPT + PD + PT")?;
        ctx.eq(vm.store.frames().inner().live(), 4, "four frames leased")?;
        ctx.ok(
            vm.map_4k(KX, PKX, rx(false), MapOwnership::Borrowed)
                .is_ok(),
            "map 4 KiB kernel rx",
        )?;
        let raw = window.raw_walk(root, KX);
        ctx.ok(
            raw.is_some_and(|l| !bit(l.entry, 2) && !bit(l.entry, 1) && !bit(l.entry, 63)),
            "kernel rx leaf: supervisor, read-only, executable",
        )?;
        ctx.ok(
            vm.translate(KX).is_ok_and(|t| t.permissions == rx(false)),
            "kernel rx translates",
        )?;
        ctx.eq(vm.store.live(), 7, "kernel half adds three tables")?;
        ctx.ok(
            window.raw_walk(root, U4K + PAGE).is_none(),
            "neighbouring page is not mapped",
        )?;
        let a = vm.audit();
        ctx.ok(
            a.is_ok_and(|r| (r.tables, r.leaves_4k, r.leaves_2m) == (7, 2, 0)),
            "audit counts tables and leaves",
        )?;
        *stages += 1;
        progress(Stage::Map4k);

        // ---- 2 MiB map ------------------------------------------------------
        ctx.stage = Stage::Map2m;
        ctx.ok(vm.map_2m_borrowed(U2M, P2M, rw(true)).is_ok(), "map 2 MiB")?;
        let t = vm.translate(U2M + 0x1_2345);
        ctx.ok(
            t.is_ok_and(|t| t.physical == P2M + 0x1_2345 && t.page_size == HUGE),
            "translate 2 MiB keeps offset",
        )?;
        let raw = window.raw_walk(root, U2M + 0x1_2345);
        ctx.ok(
            raw.is_some_and(|l| l.size == HUGE && l.physical == P2M + 0x1_2345 && bit(l.entry, 7)),
            "independent walk sees a PS leaf",
        )?;
        ctx.eq(vm.store.live(), 8, "2 MiB adds one PD")?;
        ctx.ok(
            vm.map_2m_borrowed(U2M + PAGE, P2M, rw(true)).is_err(),
            "misaligned 2 MiB virtual rejected",
        )?;
        ctx.ok(
            vm.map_4k(U2M + 0x1000, P4K, rw(true), MapOwnership::Borrowed) == Err(VmError::Overlap),
            "4 KiB inside a 2 MiB mapping is an overlap",
        )?;
        *peak = (*peak).max(vm.store.live());
        *stages += 1;
        progress(Stage::Map2m);

        // ---- split ----------------------------------------------------------
        let mappings_before_split = vm.mapping_count();
        if M >= SPLIT_MIN_MAPPINGS {
            ctx.stage = Stage::Split;
            ctx.ok(vm.split_2m(U2M).is_ok(), "split 2 MiB into 4 KiB pages")?;
            ctx.eq(
                vm.mapping_count(),
                mappings_before_split - 1 + 512,
                "512 leaf records replace one",
            )?;
            let t = vm.translate(U2M + 0x1_2345);
            ctx.ok(
                t.is_ok_and(|t| {
                    t.physical == P2M + 0x1_2345 && t.page_size == PAGE && t.permissions == rw(true)
                }),
                "split preserves physical offset and permissions",
            )?;
            let raw = window.raw_walk(root, U2M + 0x1_2345);
            ctx.ok(
                raw.is_some_and(|l| {
                    l.size == PAGE && l.physical == P2M + 0x1_2345 && !bit(l.entry, 7)
                }),
                "independent walk sees 4 KiB leaves after split",
            )?;
            ctx.ok(
                vm.audit()
                    .is_ok_and(|r| r.leaves_2m == 0 && r.leaves_4k == 514),
                "audit after split",
            )?;
            ctx.eq(vm.store.live(), 9, "split adds one PT")?;
            *peak = (*peak).max(vm.store.live());
            *stages += 1;
            progress(Stage::Split);
            // Unmap every split page.
            for i in 0..512u64 {
                let r = vm.unmap_4k(U2M + i * PAGE);
                if !r.is_ok_and(|u| u.physical_address == P2M + i * PAGE) {
                    return Err(Failure {
                        stage: Stage::Split,
                        check: "unmap each split page",
                    });
                }
            }
            ctx.ok(
                window.raw_walk(root, U2M).is_none(),
                "split region fully unmapped",
            )?;
            ctx.eq(vm.store.live(), 7, "empty PT and PD pruned and returned")?;
        } else {
            let r = vm.unmap_2m(U2M);
            ctx.ok(
                r.is_ok_and(|m| m.physical_address == P2M && m.huge),
                "unmap 2 MiB returns its record",
            )?;
            ctx.ok(
                window.raw_walk(root, U2M).is_none(),
                "2 MiB region unmapped",
            )?;
            ctx.eq(vm.store.live(), 7, "empty PD pruned and returned")?;
        }
        ctx.eq(
            vm.store.frames().inner().live(),
            7,
            "pruned frames returned to the allocator",
        )?;

        // ---- unmap ----------------------------------------------------------
        ctx.stage = Stage::Unmap;
        ctx.eq(
            vm.unmap_4k(U_SPARE).err(),
            Some(VmError::NotMapped),
            "unmapping an unmapped page is NotMapped",
        )?;
        // Only what the next operation records is visible after the acknowledgement.
        vm.tlb_mut().inner_mut().acknowledge_external_flush();
        let u = vm.unmap_4k(U4K);
        ctx.ok(
            u.is_ok_and(|u| u.physical_address == P4K && u.ownership == MapOwnership::Borrowed),
            "unmap returns the borrowed mapping",
        )?;
        ctx.ok(
            vm.tlb_mut().inner().covers(U4K),
            "the unmapped page is covered by a recorded invalidation (no stale translation)",
        )?;
        ctx.ok(
            window.raw_walk(root, U4K).is_none(),
            "independent walk: unmapped",
        )?;
        ctx.ok(vm.translate(U4K).is_err(), "translate: unmapped")?;
        ctx.eq(vm.store.live(), 4, "user tables pruned, kernel tables kept")?;
        ctx.ok(vm.unmap_4k(U4K).is_err(), "double unmap rejected")?;
        *stages += 1;
        progress(Stage::Unmap);

        // ---- protect (permission change) -------------------------------------
        ctx.stage = Stage::Protect;
        let maps = vm.mapping_count();
        let tables = vm.store.live();
        ctx.ok(
            vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed)
                .is_ok(),
            "map a page to change permissions of",
        )?;
        let leaf_bits = |v: u64| {
            window
                .raw_walk(root, v)
                .map(|l| (bit(l.entry, 1), bit(l.entry, 2), bit(l.entry, 63)))
        };
        ctx.eq(
            leaf_bits(U4K),
            Some((true, true, true)),
            "starts rw, user, NX",
        )?;
        // rw -> ro: exactly this page must be recorded, and no more.
        vm.tlb_mut().inner_mut().acknowledge_external_flush();
        ctx.eq(
            vm.protect_4k(U4K, ro(true)),
            Ok(rw(true)),
            "protect rw -> ro returns the old permissions",
        )?;
        let snap = vm.tlb_mut().inner().snapshot();
        ctx.ok(
            snap.pages_pending == 1 && !snap.full_flush_pending,
            "a permission change records exactly one page invalidation",
        )?;
        ctx.ok(vm.tlb_mut().inner().covers(U4K), "changed page is covered")?;
        ctx.ok(
            !vm.tlb_mut().inner().covers(U4K + PAGE),
            "neighbour is not over-claimed",
        )?;
        ctx.eq(
            leaf_bits(U4K),
            Some((false, true, true)),
            "hardware leaf: read-only, user, NX",
        )?;
        ctx.ok(
            vm.translate(U4K).is_ok_and(|t| t.permissions == ro(true)),
            "translation reports read-only",
        )?;
        let wr = AccessRequest {
            write: true,
            ..Default::default()
        };
        let ex = AccessRequest {
            execute: true,
            ..Default::default()
        };
        let us = AccessRequest {
            user: true,
            ..Default::default()
        };
        ctx.eq(
            vm.check_access(U4K, wr).err(),
            Some(VmError::Permission),
            "write to a read-only page refused",
        )?;
        ctx.eq(
            vm.check_access(U4K, ex).err(),
            Some(VmError::Permission),
            "execute of a non-executable page refused",
        )?;
        ctx.ok(vm.check_access(U4K, us).is_ok(), "user read allowed")?;
        ctx.eq(
            vm.check_access(
                U4K,
                AccessRequest {
                    write: true,
                    execute: true,
                    user: true,
                },
            )
            .err(),
            Some(VmError::Permission),
            "write+execute request is never satisfiable",
        )?;
        // ro -> rx
        ctx.eq(
            vm.protect_4k(U4K, rx(true)),
            Ok(ro(true)),
            "protect ro -> rx",
        )?;
        ctx.eq(
            leaf_bits(U4K),
            Some((false, true, false)),
            "hardware leaf: executable, not writable",
        )?;
        ctx.ok(
            vm.check_access(U4K, ex).is_ok(),
            "execute of an executable page allowed",
        )?;
        ctx.eq(
            vm.check_access(U4K, wr).err(),
            Some(VmError::Permission),
            "write to an executable page refused",
        )?;
        // Identical permissions: verified no-op, nothing recorded.
        vm.tlb_mut().inner_mut().acknowledge_external_flush();
        ctx.eq(
            vm.protect_4k(U4K, rx(true)),
            Ok(rx(true)),
            "protect to identical permissions",
        )?;
        let snap = vm.tlb_mut().inner().snapshot();
        ctx.ok(
            snap.pages_pending == 0 && !snap.full_flush_pending,
            "a no-op records nothing",
        )?;
        // Refusals change nothing.
        let wx = Perms {
            read: true,
            write: true,
            execute: true,
            user: true,
        };
        let none = Perms {
            read: false,
            write: false,
            execute: false,
            user: true,
        };
        ctx.eq(
            vm.protect_4k(U4K, wx),
            Err(VmError::Permission),
            "protect to W^X refused",
        )?;
        ctx.eq(
            vm.protect_4k(U4K, none),
            Err(VmError::Permission),
            "protect to nothing refused",
        )?;
        ctx.eq(
            vm.protect_4k(U4K, rx(false)),
            Err(VmError::OutsideLayout),
            "user -> supervisor class change refused",
        )?;
        ctx.eq(
            vm.protect_4k(U_SPARE, rw(true)),
            Err(VmError::NotMapped),
            "protect of an unmapped page refused",
        )?;
        ctx.eq(
            vm.protect_4k(U4K + 1, rw(true)),
            Err(VmError::Unaligned),
            "unaligned protect refused",
        )?;
        ctx.eq(
            leaf_bits(U4K),
            Some((false, true, false)),
            "refusals left the leaf untouched",
        )?;
        ctx.ok(
            vm.tlb_mut().inner().snapshot().pages_pending == 0,
            "refusals recorded nothing",
        )?;
        // A 2 MiB mapping cannot be protected as a 4 KiB page.
        ctx.ok(
            vm.map_2m_borrowed(U2M, P2M, rw(true)).is_ok(),
            "map 2 MiB for the huge refusal",
        )?;
        ctx.eq(
            vm.protect_4k(U2M, ro(true)),
            Err(VmError::Malformed),
            "protect of a huge mapping refused",
        )?;
        ctx.ok(vm.unmap_2m(U2M).is_ok(), "unmap the 2 MiB mapping")?;
        // Invalidation failure: the old permissions come back, verified, and are flushed.
        vm.tlb_mut().inner_mut().acknowledge_external_flush();
        vm.tlb_mut().fail.arm(0, 1);
        ctx.eq(
            vm.protect_4k(U4K, rw(true)),
            Err(VmError::TlbUncertain),
            "invalidation failure is reported",
        )?;
        ctx.eq(vm.health(), VmHealth::Healthy, "rolled back and healthy")?;
        ctx.eq(
            leaf_bits(U4K),
            Some((false, true, false)),
            "old permissions verifiably restored in hardware",
        )?;
        ctx.ok(
            vm.translate(U4K).is_ok_and(|t| t.permissions == rx(true)),
            "translation still executable",
        )?;
        ctx.ok(
            vm.tlb_mut().inner().covers(U4K),
            "the rollback issued the flush it owed",
        )?;
        // Backend write failure: nothing changed, nothing recorded.
        vm.tlb_mut().inner_mut().acknowledge_external_flush();
        vm.backend_mut().fail_write.arm(0, 1);
        ctx.eq(
            vm.protect_4k(U4K, rw(true)),
            Err(VmError::Backend),
            "write failure is reported",
        )?;
        ctx.eq(
            vm.health(),
            VmHealth::Healthy,
            "a failed first write needs no recovery",
        )?;
        ctx.eq(
            leaf_bits(U4K),
            Some((false, true, false)),
            "leaf unchanged after write failure",
        )?;
        ctx.ok(
            vm.tlb_mut().inner().snapshot().pages_pending == 0,
            "no invalidation for an unchanged leaf",
        )?;
        // Invalidation failure AND failed rollback: honest poison; the hardware may hold the
        // new permissions, so the VM must refuse new work until recovery verifies the restore.
        vm.tlb_mut().fail.arm(0, 1);
        vm.backend_mut().fail_write.arm(1, 1000);
        ctx.eq(
            vm.protect_4k(U4K, rw(true)),
            Err(VmError::TlbUncertain),
            "double failure is reported as uncertain",
        )?;
        ctx.eq(
            vm.health(),
            VmHealth::Poisoned,
            "poisoned while the restore is unverified",
        )?;
        ctx.eq(
            leaf_bits(U4K),
            Some((true, true, true)),
            "hardware holds the NEW leaf, which the VM admits",
        )?;
        ctx.eq(
            vm.protect_4k(U4K, ro(true)),
            Err(VmError::Poisoned),
            "poisoned VM refuses further changes",
        )?;
        ctx.ok(
            vm.recover().is_err(),
            "recovery fails while the fault persists",
        )?;
        vm.backend_mut().fail_write.disarm();
        ctx.ok(
            vm.recover().is_ok(),
            "recovery completes once the fault clears",
        )?;
        ctx.eq(vm.health(), VmHealth::Healthy, "healthy after recovery")?;
        ctx.eq(
            leaf_bits(U4K),
            Some((false, true, false)),
            "old permissions verifiably restored",
        )?;
        ctx.ok(vm.tlb_mut().inner().covers(U4K), "restore flushed")?;
        // And a good change still works afterwards.
        ctx.eq(
            vm.protect_4k(U4K, rw(true)),
            Ok(rx(true)),
            "protect works again after recovery",
        )?;
        ctx.eq(leaf_bits(U4K), Some((true, true, true)), "rw restored")?;
        ctx.ok(vm.unmap_4k(U4K).is_ok(), "unmap the protected page")?;
        ctx.eq(vm.mapping_count(), maps, "protect stage left no mapping")?;
        ctx.eq(vm.store.live(), tables, "protect stage left no table")?;
        ctx.ok(vm.audit().is_ok(), "audit after protect stage")?;
        *stages += 1;
        progress(Stage::Protect);

        // ---- policy ---------------------------------------------------------
        ctx.stage = Stage::Policy;
        let tables = vm.store.live();
        let maps = vm.mapping_count();
        let bad = |ctx: &mut Ctx, r: Result<(), VmError>, e: VmError, c: &'static str| {
            ctx.eq(r, Err(e), c)
        };
        let wx = Perms {
            read: true,
            write: true,
            execute: true,
            user: true,
        };
        let none = Perms {
            read: false,
            write: false,
            execute: false,
            user: true,
        };
        bad(
            ctx,
            vm.map_4k(U4K, P4K, wx, MapOwnership::Borrowed),
            VmError::Permission,
            "W^X: write+execute refused",
        )?;
        bad(
            ctx,
            vm.map_4k(U4K, P4K, none, MapOwnership::Borrowed),
            VmError::Permission,
            "empty permissions refused",
        )?;
        bad(
            ctx,
            vm.map_4k(U4K + 1, P4K, rw(true), MapOwnership::Borrowed),
            VmError::Unaligned,
            "misaligned virtual refused",
        )?;
        bad(
            ctx,
            vm.map_4k(U4K, P4K + 1, rw(true), MapOwnership::Borrowed),
            VmError::Unaligned,
            "misaligned physical refused",
        )?;
        bad(
            ctx,
            vm.map_4k(U4K, 0, rw(true), MapOwnership::Borrowed),
            VmError::Unaligned,
            "physical zero refused",
        )?;
        bad(
            ctx,
            vm.map_4k(0x0001_0000_0000_0000, P4K, rw(true), MapOwnership::Borrowed),
            VmError::NonCanonical,
            "non-canonical virtual refused",
        )?;
        bad(
            ctx,
            vm.map_4k(KX, P4K, rw(true), MapOwnership::Borrowed),
            VmError::OutsideLayout,
            "user page in the kernel half refused",
        )?;
        bad(
            ctx,
            vm.map_4k(U4K, P4K, rw(false), MapOwnership::Borrowed),
            VmError::OutsideLayout,
            "supervisor page in the user half refused",
        )?;
        bad(
            ctx,
            vm.map_4k(0, P4K, rw(true), MapOwnership::Borrowed),
            VmError::OutsideLayout,
            "null page refused",
        )?;
        let limit = cfg.physical_limit();
        bad(
            ctx,
            vm.map_4k(U4K, limit, rw(true), MapOwnership::Borrowed),
            VmError::PhysicalAddress,
            "physical address at the limit refused",
        )?;
        bad(
            ctx,
            vm.map_4k(U4K, limit - PAGE + 1, rw(true), MapOwnership::Borrowed),
            VmError::Unaligned,
            "unaligned physical at the limit refused",
        )?;
        bad(
            ctx,
            vm.map_4k(U_SPARE, root, rw(true), MapOwnership::Borrowed),
            VmError::InvalidOwnership,
            "a leaf onto the root table frame refused",
        )?;
        bad(
            ctx,
            vm.map_2m_borrowed(U2M, root & !(HUGE - 1), rw(true)),
            VmError::InvalidOwnership,
            "a 2 MiB leaf covering a table frame refused",
        )?;
        ctx.ok(
            vm.reserve_guard(U_GUARD, U_GUARD + 2 * PAGE).is_ok(),
            "guard range reserved",
        )?;
        bad(
            ctx,
            vm.map_4k(U_GUARD + PAGE, P4K, rw(true), MapOwnership::Borrowed),
            VmError::Guarded,
            "mapping inside a guard refused",
        )?;
        ctx.ok(
            vm.reserve_guard(U_GUARD + PAGE, U_GUARD + 3 * PAGE)
                .is_err(),
            "overlapping guard refused",
        )?;
        ctx.ok(
            vm.map_4k(U_SPARE, P4K, ro(true), MapOwnership::Borrowed)
                .is_ok(),
            "read-only user page maps",
        )?;
        bad(
            ctx,
            vm.map_4k(U_SPARE, P4K, ro(true), MapOwnership::Borrowed),
            VmError::Overlap,
            "duplicate virtual address refused",
        )?;
        ctx.ok(
            window
                .raw_walk(root, U_SPARE)
                .is_some_and(|l| !bit(l.entry, 1) && bit(l.entry, 63)),
            "read-only leaf is not writable and is NX",
        )?;
        ctx.ok(vm.unmap_4k(U_SPARE).is_ok(), "read-only page unmaps")?;
        ctx.eq(vm.mapping_count(), maps, "policy checks left no mapping")?;
        ctx.eq(vm.store.live(), tables, "policy checks left no table")?;
        ctx.eq(
            vm.health(),
            VmHealth::Healthy,
            "policy refusals do not poison",
        )?;
        ctx.ok(vm.audit().is_ok(), "audit after policy checks")?;
        *stages += 1;
        progress(Stage::Policy);

        // ---- owned frames ---------------------------------------------------
        ctx.stage = Stage::OwnedFrames;
        let lease = vm.allocate_frame();
        ctx.ok(lease.is_ok(), "allocate an owned data frame")?;
        let Ok(lease) = lease else { unreachable!() };
        ctx.ok(
            window.page_ptr(lease.physical()).is_some(),
            "data frame lies inside the window",
        )?;
        ctx.ok(
            window.fill_and_verify(lease.physical(), 0xA5),
            "data frame is real writable memory",
        )?;
        ctx.ok(
            vm.map_4k(
                U_OWNED,
                lease.physical(),
                rw(true),
                MapOwnership::Owned(lease),
            )
            .is_ok(),
            "map the owned frame",
        )?;
        ctx.ok(
            vm.translate(U_OWNED)
                .is_ok_and(|t| t.physical == lease.physical()),
            "owned mapping translates to the leased frame",
        )?;
        ctx.eq(
            vm.release_frame(lease),
            Err(VmError::InvalidOwnership),
            "mapped frame cannot be released",
        )?;
        ctx.eq(
            vm.teardown(),
            Err(VmError::MappingsRemain),
            "teardown refused while a mapping exists",
        )?;
        ctx.ok(
            vm.audit().is_ok(),
            "refused teardown reclaimed nothing reachable",
        )?;
        ctx.ok(
            window.raw_walk(root, U_OWNED).is_some(),
            "mapping still reachable after refused teardown",
        )?;
        let u = vm.unmap_4k(U_OWNED);
        ctx.ok(
            u.is_ok_and(|u| u.ownership == MapOwnership::Owned(lease)),
            "unmap hands the lease back",
        )?;
        ctx.ok(vm.unmap_4k(KX).is_ok(), "unmap the kernel page")?;
        ctx.eq(vm.store.live(), 1, "only the root remains")?;
        ctx.eq(
            vm.teardown(),
            Err(VmError::FramesRemain),
            "teardown refused while a data frame is owned",
        )?;
        ctx.ok(vm.release_frame(lease).is_ok(), "release the data frame")?;
        ctx.eq(
            vm.release_frame(lease),
            Err(VmError::InvalidOwnership),
            "double release refused",
        )?;
        ctx.eq(
            vm.map_4k(
                U_OWNED,
                lease.physical(),
                rw(true),
                MapOwnership::Owned(lease),
            ),
            Err(VmError::InvalidOwnership),
            "stale lease refused by map",
        )?;
        let second = vm.allocate_frame();
        ctx.ok(
            second.is_ok_and(|s| {
                s.generation() != lease.generation() || s.physical() != lease.physical()
            }),
            "reallocation yields a distinct lease",
        )?;
        let Ok(second) = second else { unreachable!() };
        ctx.ok(
            vm.map_4k(
                U_OWNED,
                second.physical() + PAGE,
                rw(true),
                MapOwnership::Owned(second),
            )
            .is_err(),
            "lease for a different physical address refused",
        )?;
        ctx.ok(vm.release_frame(second).is_ok(), "release the second frame")?;
        ctx.eq(
            vm.health(),
            VmHealth::Healthy,
            "ownership refusals do not poison",
        )?;
        *stages += 1;
        progress(Stage::OwnedFrames);

        // ---- teardown -------------------------------------------------------
        ctx.stage = Stage::Teardown;
        ctx.eq(vm.mapping_count(), 0, "no mapping remains")?;
        ctx.eq(vm.store.live(), 1, "only the root remains")?;
        ctx.ok(vm.teardown().is_ok(), "teardown succeeds")?;
        ctx.eq(
            vm.teardown(),
            Err(VmError::AlreadyTornDown),
            "second teardown refused",
        )?;
        ctx.eq(
            vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed),
            Err(VmError::Inactive),
            "a torn-down VM refuses new mappings",
        )?;
        ctx.eq(
            vm.store.frames().inner().live(),
            0,
            "every leased frame returned",
        )?;
        ctx.eq(
            vm.backend().inner().registered_count(),
            0,
            "no table registration remains",
        )?;
        ctx.ok(
            vm.store.check_invariants(),
            "ownership ledger invariants hold",
        )?;
        *flush_seen = vm.tlb_mut().inner().snapshot().full_flush_pending;
        ctx.ok(
            *flush_seen,
            "invalidation was recorded (and only recorded) for the inactive root",
        )?;
        *stages += 1;
    }
    expect_allocator_baseline(
        allocator,
        baseline,
        ctx,
        "teardown returned every frame to the allocator",
    )?;
    progress(Stage::Teardown);
    Ok(())
}

/// Build a healthy VM with exactly one mapping at `U4K`.
fn mapped_vm<'a, const R: usize, const A: usize, const K: usize, const M: usize>(
    allocator: &'a mut FrameAllocator<R, A>,
    window: &Window,
    cfg: VmConfig,
    ctx: &mut Ctx,
) -> Result<Vm<'a, R, A, K, M>, Failure> {
    let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
    let created = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg);
    ctx.ok(created.is_ok(), "scenario VM is created")?;
    let Ok(mut vm) = created else { unreachable!() };
    ctx.ok(
        vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed)
            .is_ok(),
        "scenario mapping",
    )?;
    Ok(vm)
}

/// After a failed operation: recover, then require the exact clean picture.
fn recovered_clean<const R: usize, const A: usize, const K: usize, const M: usize>(
    vm: &mut Vm<'_, R, A, K, M>,
    tables: usize,
    ctx: &mut Ctx,
) -> Result<(), Failure> {
    if vm.health() != VmHealth::Healthy {
        ctx.ok(vm.recover().is_ok(), "recovery completes once faults clear")?;
    }
    ctx.eq(vm.health(), VmHealth::Healthy, "healthy after recovery")?;
    ctx.eq(vm.ledger_len(), 0, "recovery ledger empty")?;
    ctx.eq(vm.pending_cleanup_count(), 0, "no pending store lease")?;
    ctx.eq(vm.outstanding_obligations(), 0, "no obligation outstanding")?;
    ctx.eq(vm.store.live(), tables, "table count matches")?;
    ctx.eq(
        vm.store.frames().inner().live(),
        tables,
        "leased frames match tables",
    )?;
    ctx.eq(
        vm.backend().inner().registered_count(),
        tables,
        "registrations match tables",
    )?;
    ctx.ok(vm.store.check_invariants(), "ledger invariants")?;
    ctx.ok(
        vm.audit().is_ok_and(|r| r.tables == tables),
        "audit matches reachability",
    )
}

fn injected<const R: usize, const A: usize, const K: usize, const M: usize>(
    allocator: &mut FrameAllocator<R, A>,
    window: &Window,
    cfg: VmConfig,
    baseline: u64,
    ctx: &mut Ctx,
) -> Result<u8, Failure> {
    let mut n = 0u8;
    // I1: the very first table of a new region cannot be allocated.
    {
        let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
        let created = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg);
        let Ok(mut vm) = created else {
            return Err(Failure {
                stage: ctx.stage,
                check: "scenario VM is created (I1)",
            });
        };
        vm.store.frames_mut().fail_allocate.arm(0, 1);
        ctx.ok(
            vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed)
                .is_err(),
            "I1 allocation failure reported",
        )?;
        ctx.eq(vm.mapping_count(), 0, "I1 no mapping")?;
        recovered_clean(&mut vm, 1, ctx)?;
        ctx.ok(
            window.raw_walk(vm.root_physical(), U4K).is_none(),
            "I1 nothing reachable",
        )?;
        ctx.ok(vm.teardown().is_ok(), "I1 teardown")?;
    }
    expect_allocator_baseline(allocator, baseline, ctx, "I1 frames returned")?;
    n += 1;
    // I2: the third table of a new region cannot be allocated (two already created).
    {
        let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
        let Ok(mut vm) = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg) else {
            return Err(Failure {
                stage: ctx.stage,
                check: "scenario VM is created (I2)",
            });
        };
        vm.store.frames_mut().fail_allocate.arm(2, 1);
        ctx.ok(
            vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed)
                .is_err(),
            "I2 allocation failure reported",
        )?;
        recovered_clean(&mut vm, 1, ctx)?;
        let root = vm.root_physical();
        ctx.ok(
            (0..512).all(|i| window.raw_entry(root, i) == Some(0)),
            "I2 root links rolled back",
        )?;
        ctx.ok(vm.teardown().is_ok(), "I2 teardown")?;
    }
    expect_allocator_baseline(allocator, baseline, ctx, "I2 frames returned")?;
    n += 1;
    // I3: a link write fails, and so does every rollback write -> Poisoned. Frames
    // that may still be reachable must NOT be returned until recovery verifies the
    // unlinks.
    {
        let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
        let Ok(mut vm) = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg) else {
            return Err(Failure {
                stage: ctx.stage,
                check: "scenario VM is created (I3)",
            });
        };
        vm.backend_mut().fail_write.arm(2, 1000);
        ctx.eq(
            vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed),
            Err(VmError::TlbUncertain),
            "I3 rollback failure is reported honestly",
        )?;
        ctx.eq(vm.health(), VmHealth::Poisoned, "I3 VM is poisoned")?;
        let root = vm.root_physical();
        ctx.ok(
            window.raw_entry(root, 0).is_some_and(|e| e != 0),
            "I3 link is still reachable",
        )?;
        ctx.eq(
            vm.store.frames().inner().live(),
            4,
            "I3 reachable frames are retained",
        )?;
        ctx.ok(vm.outstanding_obligations() > 0, "I3 obligations recorded")?;
        ctx.eq(
            vm.map_4k(U_SPARE, P4K, rw(true), MapOwnership::Borrowed),
            Err(VmError::Poisoned),
            "I3 poisoned VM refuses new work",
        )?;
        ctx.eq(
            vm.teardown().err(),
            Some(VmError::Poisoned),
            "I3 poisoned VM refuses teardown",
        )?;
        ctx.eq(
            vm.store.frames().inner().live(),
            4,
            "I3 refused teardown reclaimed nothing",
        )?;
        ctx.ok(
            vm.recover().is_err(),
            "I3 recovery fails while the fault persists",
        )?;
        ctx.eq(
            vm.store.frames().inner().live(),
            4,
            "I3 failed recovery reclaimed nothing",
        )?;
        vm.backend_mut().fail_write.disarm();
        recovered_clean(&mut vm, 1, ctx)?;
        ctx.ok(
            (0..512).all(|i| window.raw_entry(root, i) == Some(0)),
            "I3 links verifiably removed",
        )?;
        ctx.ok(vm.teardown().is_ok(), "I3 teardown after recovery")?;
    }
    expect_allocator_baseline(allocator, baseline, ctx, "I3 frames returned")?;
    n += 1;
    // I4: unmapping prunes tables but the frame release fails -> CleanupPending.
    {
        let mut vm = mapped_vm::<R, A, K, M>(allocator, window, cfg, ctx)?;
        vm.store.frames_mut().fail_release.arm(0, 1);
        ctx.eq(
            vm.unmap_4k(U4K).err(),
            Some(VmError::Table),
            "I4 release failure is not reported as success",
        )?;
        ctx.eq(vm.mapping_count(), 0, "I4 mapping removal committed")?;
        ctx.eq(
            vm.health(),
            VmHealth::CleanupPending,
            "I4 cleanup is pending",
        )?;
        ctx.eq(vm.ledger_len(), 1, "I4 the owed release is recorded")?;
        ctx.eq(
            vm.store.frames().inner().live(),
            2,
            "I4 the unreturned frame stays owned",
        )?;
        ctx.ok(vm.audit().is_err(), "I4 audit refuses a half-cleaned VM")?;
        ctx.eq(
            vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed),
            Err(VmError::CleanupPending),
            "I4 new work refused until cleanup completes",
        )?;
        recovered_clean(&mut vm, 1, ctx)?;
        ctx.ok(
            vm.recover().is_ok_and(|r| r == Default::default()),
            "I4 recovery is idempotent",
        )?;
        ctx.ok(vm.teardown().is_ok(), "I4 teardown")?;
    }
    expect_allocator_baseline(allocator, baseline, ctx, "I4 frames returned")?;
    n += 1;
    // I5: backend unregistration fails while pruning.
    {
        let mut vm = mapped_vm::<R, A, K, M>(allocator, window, cfg, ctx)?;
        vm.backend_mut().fail_unregister.arm(0, 1);
        ctx.eq(
            vm.unmap_4k(U4K).err(),
            Some(VmError::Table),
            "I5 unregistration failure reported",
        )?;
        ctx.eq(vm.health(), VmHealth::CleanupPending, "I5 cleanup pending")?;
        ctx.eq(
            vm.backend().inner().registered_count(),
            2,
            "I5 registration retained",
        )?;
        ctx.eq(vm.store.frames().inner().live(), 2, "I5 frame retained")?;
        recovered_clean(&mut vm, 1, ctx)?;
        ctx.ok(vm.teardown().is_ok(), "I5 teardown")?;
    }
    expect_allocator_baseline(allocator, baseline, ctx, "I5 frames returned")?;
    n += 1;
    // I6: lease validation rejects a freshly leased table frame.
    {
        let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
        let Ok(mut vm) = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg) else {
            return Err(Failure {
                stage: ctx.stage,
                check: "scenario VM is created (I6)",
            });
        };
        vm.store.frames_mut().reject_validate.arm(0, 1);
        ctx.ok(
            vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed)
                .is_err(),
            "I6 rejected lease reported",
        )?;
        ctx.eq(vm.mapping_count(), 0, "I6 no mapping")?;
        recovered_clean(&mut vm, 1, ctx)?;
        ctx.ok(vm.teardown().is_ok(), "I6 teardown")?;
    }
    expect_allocator_baseline(allocator, baseline, ctx, "I6 frames returned")?;
    n += 1;
    // I7: table registration fails in the backend.
    {
        let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
        let Ok(mut vm) = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg) else {
            return Err(Failure {
                stage: ctx.stage,
                check: "scenario VM is created (I7)",
            });
        };
        vm.backend_mut().fail_register.arm(1, 1);
        ctx.ok(
            vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed)
                .is_err(),
            "I7 registration failure reported",
        )?;
        recovered_clean(&mut vm, 1, ctx)?;
        ctx.ok(vm.teardown().is_ok(), "I7 teardown")?;
    }
    expect_allocator_baseline(allocator, baseline, ctx, "I7 frames returned")?;
    n += 1;
    // I8: the leaf invalidation fails during unmap; whatever the VM decides, its
    // answer must agree with the real tables.
    {
        let mut vm = mapped_vm::<R, A, K, M>(allocator, window, cfg, ctx)?;
        vm.tlb_mut().fail.arm(0, 1);
        ctx.ok(
            vm.unmap_4k(U4K).is_err(),
            "I8 invalidation failure reported",
        )?;
        if vm.health() != VmHealth::Healthy {
            ctx.ok(vm.recover().is_ok(), "I8 recovery completes")?;
        }
        let root = vm.root_physical();
        let vm_says = vm.translate(U4K).is_ok();
        let raw_says = window.raw_walk(root, U4K).is_some();
        ctx.eq(vm_says, raw_says, "I8 VM and raw page walk agree")?;
        ctx.eq(
            vm.mapping_count(),
            usize::from(vm_says),
            "I8 mapping ledger agrees with the tables",
        )?;
        ctx.eq(vm.health(), VmHealth::Healthy, "I8 healthy")?;
        if vm_says {
            ctx.ok(
                vm.unmap_4k(U4K).is_ok(),
                "I8 restored mapping can still be unmapped",
            )?;
        }
        ctx.ok(vm.audit().is_ok(), "I8 audit")?;
        ctx.ok(vm.teardown().is_ok(), "I8 teardown")?;
    }
    expect_allocator_baseline(allocator, baseline, ctx, "I8 frames returned")?;
    n += 1;
    // I9: the final full flush fails during teardown: the VM must stay owned.
    {
        let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
        let Ok(mut vm) = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg) else {
            return Err(Failure {
                stage: ctx.stage,
                check: "scenario VM is created (I9)",
            });
        };
        vm.tlb_mut().fail.arm(0, 1);
        ctx.eq(
            vm.teardown().err(),
            Some(VmError::TlbUncertain),
            "I9 flush failure refuses teardown",
        )?;
        ctx.eq(
            vm.store.frames().inner().live(),
            1,
            "I9 refused teardown kept the root",
        )?;
        ctx.ok(vm.teardown().is_ok(), "I9 retry succeeds")?;
    }
    expect_allocator_baseline(allocator, baseline, ctx, "I9 frames returned")?;
    n += 1;
    Ok(n)
}
