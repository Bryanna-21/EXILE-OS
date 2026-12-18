//! Exhaustive single-point fault sweep over a fixed workload (Mission F3 hardening).
//!
//! A dry run of the workload counts how many times each dependency channel is
//! consulted (frame allocation, lease validation, frame release, table
//! registration, entry writes, table unregistration, TLB invalidation). The sweep
//! then re-runs the workload on a fresh address space once per *(channel, call
//! index)* with a failure injected exactly there, in two modes:
//!
//! * single-shot: only that call fails (the fault is transient);
//! * persistent: that call and every later call on the channel fail until the
//!   workload ends, then the fault is lifted and `recover()` must succeed.
//!
//! After EVERY workload step, in EVERY run, it checks against an independent raw
//! page walk through the physical window:
//!
//! * soundness (always, even while poisoned): every table frame reachable from the
//!   root is still owned by the VM. A frame is never returned while reachable;
//! * consistency (whenever healthy): ledgers agree, `audit` agrees with raw
//!   reachability, and for every tracked address the VM's translation equals what the
//!   hardware tables say.
//!
//! Each run ends by clearing faults, recovering, unmapping what remains, releasing
//! data frames and tearing down; the allocator must be back at its baseline. This
//! is host- and kernel-usable (no `std`); it touches only an inactive root.
use super::super::{
    frame_source::FrameLease,
    protect::AccessRequest,
    space::{MapOwnership, VmConfig, VmHealth},
};
use super::hw_selftest::{
    Ctx, Failure, KX, P2M, P4K, PAGE, PHYS_MASK, PKX, Stage, U_OWNED, U2M, U4K, Vm, Window,
    expect_allocator_baseline, parts, ro, rw, rx,
};
use crate::frame_alloc::FrameAllocator;

/// How many consecutive calls a persistent fault keeps failing.
const PERSISTENT: usize = 1_000_000;
const TRACKED: [u64; 5] = [U4K, U4K + PAGE, KX, U2M, U_OWNED];
const CHANNELS: [&str; 7] = [
    "alloc",
    "validate",
    "frame-release",
    "register",
    "write",
    "unregister",
    "tlb",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepReport {
    /// Distinct (channel, call index) injection points exercised.
    pub points: u32,
    /// Workload executions (dry run + two modes per point).
    pub runs: u32,
    /// Calls the dry run observed on each channel, in `CHANNELS` order.
    pub calls: [usize; 7],
}

/// Which injection a failing run was executing (for diagnostics only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepPoint {
    pub channel: &'static str,
    pub index: usize,
    pub persistent: bool,
}

impl SweepPoint {
    pub const fn none() -> Self {
        Self {
            channel: "dry-run",
            index: 0,
            persistent: false,
        }
    }
}

fn arm<const R: usize, const A: usize, const K: usize, const M: usize>(
    vm: &mut Vm<'_, R, A, K, M>,
    channel: usize,
    skip: usize,
    count: usize,
) {
    match channel {
        0 => vm.store.frames_mut().fail_allocate.arm(skip, count),
        1 => vm.store.frames_mut().reject_validate.arm(skip, count),
        2 => vm.store.frames_mut().fail_release.arm(skip, count),
        3 => vm.backend_mut().fail_register.arm(skip, count),
        4 => vm.backend_mut().fail_write.arm(skip, count),
        5 => vm.backend_mut().fail_unregister.arm(skip, count),
        _ => vm.tlb_mut().fail.arm(skip, count),
    }
}

fn disarm_all<const R: usize, const A: usize, const K: usize, const M: usize>(
    vm: &mut Vm<'_, R, A, K, M>,
) {
    for c in 0..CHANNELS.len() {
        arm(vm, c, 0, 0);
    }
}

fn seen<const R: usize, const A: usize, const K: usize, const M: usize>(
    vm: &mut Vm<'_, R, A, K, M>,
    channel: usize,
) -> usize {
    match channel {
        0 => vm.store.frames_mut().fail_allocate.seen(),
        1 => vm.store.frames_mut().reject_validate.seen(),
        2 => vm.store.frames_mut().fail_release.seen(),
        3 => vm.backend_mut().fail_register.seen(),
        4 => vm.backend_mut().fail_write.seen(),
        5 => vm.backend_mut().fail_unregister.seen(),
        _ => vm.tlb_mut().fail.seen(),
    }
}

fn reset_seen<const R: usize, const A: usize, const K: usize, const M: usize>(
    vm: &mut Vm<'_, R, A, K, M>,
) {
    vm.store.frames_mut().fail_allocate.reset_seen();
    vm.store.frames_mut().reject_validate.reset_seen();
    vm.store.frames_mut().fail_release.reset_seen();
    vm.backend_mut().fail_register.reset_seen();
    vm.backend_mut().fail_write.reset_seen();
    vm.backend_mut().fail_unregister.reset_seen();
    vm.tlb_mut().fail.reset_seen();
}

const OPS: usize = 14;

/// One workload step. Results are deliberately ignored: the point is what the
/// checks find afterwards, whichever way the step went.
fn step<const R: usize, const A: usize, const K: usize, const M: usize>(
    vm: &mut Vm<'_, R, A, K, M>,
    lease: &mut Option<FrameLease>,
    op: usize,
) {
    match op {
        0 => {
            let _ = vm.map_4k(U4K, P4K, rw(true), MapOwnership::Borrowed);
        }
        1 => {
            let _ = vm.map_4k(U4K + PAGE, P4K + PAGE, rw(true), MapOwnership::Borrowed);
        }
        2 => {
            let _ = vm.protect_4k(U4K, ro(true));
        }
        3 => {
            let _ = vm.map_4k(KX, PKX, rx(false), MapOwnership::Borrowed);
        }
        4 => {
            let _ = vm.protect_4k(U4K, rx(true));
        }
        5 => {
            let _ = vm.map_2m_borrowed(U2M, P2M, rw(true));
        }
        6 => {
            let _ = vm.unmap_2m(U2M);
        }
        7 => {
            if lease.is_none() {
                *lease = vm.allocate_frame().ok();
            }
        }
        8 => {
            if let Some(l) = *lease {
                let _ = vm.map_4k(U_OWNED, l.physical(), rw(true), MapOwnership::Owned(l));
            }
        }
        9 => {
            let _ = vm.unmap_4k(U_OWNED);
        }
        10 => {
            if let Some(l) = *lease {
                if vm.release_frame(l).is_ok() {
                    *lease = None;
                }
            }
        }
        11 => {
            let _ = vm.unmap_4k(U4K + PAGE);
        }
        12 => {
            let _ = vm.unmap_4k(U4K);
        }
        _ => {
            let _ = vm.unmap_4k(KX);
        }
    }
}

/// Raw reachability from the root, independent of the VM's bookkeeping. Returns the
/// number of distinct table frames reachable, and whether every one is still owned.
fn reachable<const R: usize, const A: usize, const K: usize, const M: usize>(
    vm: &Vm<'_, R, A, K, M>,
    window: &Window,
) -> Option<(usize, bool)> {
    let mut stack = [(0u64, 0u8); 40];
    let mut seen_tables = [0u64; 40];
    let (mut sp, mut n) = (1usize, 0usize);
    stack[0] = (vm.root_physical(), 4);
    let mut owned = true;
    while sp > 0 {
        sp -= 1;
        let (table, level) = stack[sp];
        if seen_tables[..n].contains(&table) {
            continue;
        }
        if n == seen_tables.len() {
            return None;
        }
        seen_tables[n] = table;
        n += 1;
        owned &= vm.store.contains(table);
        if level == 1 {
            continue;
        }
        for i in 0..512 {
            let e = window.raw_entry(table, i)?;
            if e & 1 == 0 || (level == 2 && e & 0x80 != 0) {
                continue;
            }
            if sp == stack.len() {
                return None;
            }
            stack[sp] = (e & PHYS_MASK, level - 1);
            sp += 1;
        }
    }
    Some((n, owned))
}

/// Observing the VM must not trip or consume an injection: the store's invariant check
/// calls `FrameSource::validate`, so that channel is paused around every check.
fn check_step<const R: usize, const A: usize, const K: usize, const M: usize>(
    ctx: &mut Ctx,
    vm: &mut Vm<'_, R, A, K, M>,
    window: &Window,
    lease: &Option<FrameLease>,
) -> Result<(), Failure> {
    vm.store.frames_mut().reject_validate.pause();
    let r = check_step_inner(ctx, vm, window, lease);
    vm.store.frames_mut().reject_validate.resume();
    r
}

fn check_step_inner<const R: usize, const A: usize, const K: usize, const M: usize>(
    ctx: &mut Ctx,
    vm: &mut Vm<'_, R, A, K, M>,
    window: &Window,
    _lease: &Option<FrameLease>,
) -> Result<(), Failure> {
    let root = vm.root_physical();
    let r = reachable(vm, window);
    ctx.ok(r.is_some(), "raw reachability walk completes")?;
    let (tables_reachable, owned) = r.unwrap_or((0, false));
    ctx.ok(
        owned,
        "SOUNDNESS: every reachable table frame is still owned by the VM",
    )?;
    ctx.ok(
        vm.store.check_invariants(),
        "ownership ledger invariants hold",
    )?;
    if vm.health() != VmHealth::Healthy {
        return Ok(());
    }
    ctx.eq(vm.ledger_len(), 0, "healthy VM has an empty ledger")?;
    ctx.eq(vm.pending_cleanup_count(), 0, "healthy VM owes no lease")?;
    ctx.eq(
        vm.store.live(),
        tables_reachable,
        "every owned table is reachable and every reachable table is owned",
    )?;
    ctx.eq(
        vm.backend().inner().registered_count(),
        vm.store.live(),
        "backend registrations match the store",
    )?;
    ctx.eq(
        vm.store.frames().inner().live(),
        vm.store.live() + vm.data_frame_len,
        "leased frames are exactly tables plus data frames",
    )?;
    ctx.ok(
        vm.audit().is_ok_and(|a| a.tables == tables_reachable),
        "audit agrees with raw reachability",
    )?;
    let mut mapped = 0usize;
    for v in TRACKED {
        let hw = window.raw_walk(root, v);
        let sw = vm.translate(v);
        ctx.eq(
            hw.is_some(),
            sw.is_ok(),
            "translate agrees with the raw walk about presence",
        )?;
        if let (Some(h), Ok(t)) = (hw, sw) {
            mapped += 1;
            ctx.ok(
                h.physical == t.physical && h.size == t.page_size,
                "translate agrees with the raw walk about target and size",
            )?;
            ctx.ok(
                (h.entry >> 1) & 1 == u64::from(t.permissions.write)
                    && (h.entry >> 63) & 1 == u64::from(!t.permissions.execute),
                "translate agrees with the raw walk about W and NX",
            )?;
        }
    }
    ctx.eq(
        vm.mapping_count(),
        mapped,
        "mapping ledger agrees with the hardware tables",
    )?;
    let wr = AccessRequest {
        write: true,
        ..Default::default()
    };
    ctx.ok(
        vm.check_access(U4K, wr).is_ok() == vm.translate(U4K).is_ok_and(|t| t.permissions.write),
        "access check agrees with translation",
    )
}

/// Clears faults, recovers, empties the VM and tears it down.
fn finish<const R: usize, const A: usize, const K: usize, const M: usize>(
    ctx: &mut Ctx,
    vm: &mut Vm<'_, R, A, K, M>,
    window: &Window,
    lease: &mut Option<FrameLease>,
) -> Result<(), Failure> {
    disarm_all(vm);
    if vm.health() != VmHealth::Healthy {
        ctx.ok(vm.recover().is_ok(), "recovery completes once faults clear")?;
    }
    ctx.eq(vm.health(), VmHealth::Healthy, "healthy after recovery")?;
    check_step(ctx, vm, window, lease)?;
    let mut todo = [(0u64, false); 16];
    let mut n = 0;
    for m in vm.mappings() {
        ctx.ok(n < todo.len(), "tracked mappings fit the cleanup list")?;
        todo[n] = (m.virtual_address, m.huge);
        n += 1;
    }
    for &(v, huge) in &todo[..n] {
        let ok = if huge {
            vm.unmap_2m(v).is_ok()
        } else {
            vm.unmap_4k(v).is_ok()
        };
        ctx.ok(ok, "cleanup unmap succeeds on a healthy VM")?;
    }
    let mut frames = [None; 16];
    let mut f = 0;
    for l in vm.data_frames.iter().flatten() {
        ctx.ok(f < frames.len(), "data frames fit the cleanup list")?;
        frames[f] = Some(*l);
        f += 1;
    }
    for l in frames.iter().flatten() {
        ctx.ok(
            vm.release_frame(*l).is_ok(),
            "cleanup releases the data frame",
        )?;
    }
    *lease = None;
    ctx.eq(vm.store.live(), 1, "only the root remains")?;
    ctx.ok(vm.teardown().is_ok(), "teardown succeeds after recovery")?;
    ctx.eq(
        vm.store.frames().inner().live(),
        0,
        "every leased frame returned",
    )?;
    ctx.eq(
        vm.backend().inner().registered_count(),
        0,
        "no registration remains",
    )
}

/// Runs the workload once on a fresh VM. `inject` is `(channel, call index,
/// persistent)`; `None` is the dry run, which reports the calls seen per channel.
#[allow(clippy::too_many_arguments)]
fn one_run<const R: usize, const A: usize, const K: usize, const M: usize>(
    allocator: &mut FrameAllocator<R, A>,
    window: &Window,
    cfg: VmConfig,
    ctx: &mut Ctx,
    inject: Option<(usize, usize, bool)>,
    calls: &mut [usize; 7],
) -> Result<(), Failure> {
    let (frames, backend, tlb) = parts::<R, A, K>(allocator, window, ctx)?;
    let created = Vm::<R, A, K, M>::new(frames, backend, tlb, cfg);
    ctx.ok(created.is_ok(), "sweep VM is created")?;
    let Ok(mut vm) = created else { unreachable!() };
    reset_seen(&mut vm);
    if let Some((c, i, persistent)) = inject {
        arm(&mut vm, c, i, if persistent { PERSISTENT } else { 1 });
    }
    let mut lease = None;
    for op in 0..OPS {
        step(&mut vm, &mut lease, op);
        check_step(ctx, &mut vm, window, &lease)?;
    }
    if inject.is_none() {
        for (c, slot) in calls.iter_mut().enumerate() {
            *slot = seen(&mut vm, c);
        }
    }
    finish(ctx, &mut vm, window, &mut lease)
}

/// Runs the whole sweep. `stride` 1 visits every injection point; a larger stride
/// samples every `stride`-th call per channel (used where time or stack is tight;
/// the report says how many points were actually exercised).
#[allow(clippy::too_many_arguments)]
pub(super) fn run<const R: usize, const A: usize, const K: usize, const M: usize>(
    allocator: &mut FrameAllocator<R, A>,
    window: &Window,
    cfg: VmConfig,
    baseline: u64,
    ctx: &mut Ctx,
    stride: usize,
    last: &mut SweepPoint,
) -> Result<SweepReport, Failure> {
    ctx.stage = Stage::Sweep;
    let stride = stride.max(1);
    let mut calls = [0usize; 7];
    *last = SweepPoint::none();
    one_run::<R, A, K, M>(allocator, window, cfg, ctx, None, &mut calls)?;
    expect_allocator_baseline(allocator, baseline, ctx, "dry run returned every frame")?;
    ctx.ok(
        calls.iter().all(|c| *c > 0),
        "the workload exercises every injection channel",
    )?;
    let (mut points, mut runs) = (0u32, 1u32);
    for (c, name) in CHANNELS.iter().enumerate() {
        for i in (0..calls[c]).step_by(stride) {
            points += 1;
            for persistent in [false, true] {
                *last = SweepPoint {
                    channel: name,
                    index: i,
                    persistent,
                };
                one_run::<R, A, K, M>(
                    allocator,
                    window,
                    cfg,
                    ctx,
                    Some((c, i, persistent)),
                    &mut calls.clone(),
                )?;
                runs += 1;
                expect_allocator_baseline(
                    allocator,
                    baseline,
                    ctx,
                    "a fault-injected run returned every frame",
                )?;
            }
        }
    }
    Ok(SweepReport {
        points,
        runs,
        calls,
    })
}
