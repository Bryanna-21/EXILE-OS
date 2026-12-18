//! F3 host evidence for the hardware self-test engine: the engine runs over a host
//! heap window and a real `FrameAllocator`. This is model-level evidence only; it
//! is NOT hardware or QEMU validation.
use crate::e3::vm::{
    mission_f::hw_selftest::{Failure, Report, SPLIT_MIN_MAPPINGS, Stage, Window, run},
    space::VmConfig,
};
use crate::frame_alloc::{FrameAllocator, FrameRange};
extern crate std;
use std::{boxed::Box, vec::Vec};

#[repr(align(4096))]
#[allow(dead_code)] // backing storage: only reached through the raw window pointer
struct Page([u8; 4096]);

const PHYS: u64 = 0x0200_0000;

fn host_window(pages: usize) -> Box<[Page]> {
    (0..pages).map(|_| Page([0xAA; 4096])).collect()
}

fn run_profile<const K: usize, const M: usize>(
    mem: &mut [Page],
    free_pages: u64,
    cfg: VmConfig,
    log: &mut Vec<&'static str>,
) -> (Result<Report, Failure>, FrameAllocator<32, 64>) {
    let mut allocator = FrameAllocator::<32, 64>::new();
    allocator
        .add_range(FrameRange::new(PHYS, free_pages).unwrap())
        .unwrap();
    // SAFETY: `mem` is a live, page-aligned, writable buffer standing in for the
    // physical window starting at `PHYS`; it outlives the call and nothing else
    // touches it.
    let window = unsafe { Window::new(PHYS, mem.len() as u64 * 4096, mem.as_mut_ptr().cast()) };
    let r = run::<32, 64, K, M>(&mut allocator, &window, cfg, 1, &mut |s: Stage| {
        log.push(s.name())
    });
    (r, allocator)
}

/// The full VM is far larger than a default test-thread stack.
fn on_big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap()
}

const CFG: VmConfig = VmConfig::new(true, 52);

#[test]
fn full_profile_runs_every_stage_including_split() {
    on_big_stack(|| {
        let mut mem = host_window(64);
        let mut log = Vec::new();
        let (r, allocator) = run_profile::<24, 520>(&mut mem, 64, CFG, &mut log);
        let r = r.unwrap();
        assert!(r.split_ran);
        assert_eq!(r.stages, 12);
        assert!(r.sweep_points >= 90 && r.sweep_runs == 1 + 2 * r.sweep_points);
        assert_eq!(r.injected_scenarios, 9);
        assert_eq!(r.baseline_pages, 0);
        assert_eq!(r.final_pages, 0);
        assert!(r.deferred_full_flushes_seen);
        assert_eq!(
            r.peak_tables, 9,
            "root + 2x(PDPT,PD,PT) + extra PD + split PT"
        );
        assert!(r.checks > 150, "{} checks", r.checks);
        assert_eq!(
            log,
            [
                "create-failures",
                "root",
                "map-4k",
                "map-2m",
                "split",
                "unmap",
                "protect",
                "policy",
                "owned-frames",
                "teardown",
                "injected-failures",
                "fault-sweep"
            ]
        );
        assert_eq!(allocator.allocated_pages(), 0);
        allocator.audit().unwrap();
    });
}

#[test]
fn kernel_profile_skips_split_but_keeps_everything_else() {
    on_big_stack(|| {
        let mut mem = host_window(64);
        let mut log = Vec::new();
        let (r, allocator) = run_profile::<16, 24>(&mut mem, 64, CFG, &mut log);
        let r = r.unwrap();
        assert!(!r.split_ran);
        assert!(24 < SPLIT_MIN_MAPPINGS);
        assert_eq!(r.stages, 11);
        assert!(r.sweep_points >= 90);
        assert!(!log.contains(&"split"));
        assert_eq!(r.peak_tables, 8);
        assert_eq!((r.baseline_pages, r.final_pages), (0, 0));
        assert_eq!(allocator.allocated_pages(), 0);
        allocator.audit().unwrap();
    });
}

#[test]
fn engine_preserves_preexisting_allocations() {
    on_big_stack(|| {
        let mut mem = host_window(64);
        let mut allocator = FrameAllocator::<32, 64>::new();
        allocator
            .add_range(FrameRange::new(PHYS, 64).unwrap())
            .unwrap();
        let held = allocator.allocate(3).unwrap();
        // SAFETY: as in `run_profile`.
        let window = unsafe { Window::new(PHYS, 64 * 4096, mem.as_mut_ptr().cast()) };
        let r = run::<32, 64, 16, 24>(&mut allocator, &window, CFG, 1, &mut |_| {}).unwrap();
        assert_eq!((r.baseline_pages, r.final_pages), (3, 3));
        assert_eq!(allocator.allocated_pages(), 3);
        allocator.release(held).unwrap();
        allocator.audit().unwrap();
    });
}

#[test]
fn exhausted_allocator_is_reported_not_papered_over() {
    on_big_stack(|| {
        let mut mem = host_window(64);
        let mut log = Vec::new();
        // Only three free frames: the PDPT/PD/PT of the first mapping cannot all exist.
        let (r, _allocator) = run_profile::<16, 24>(&mut mem, 3, CFG, &mut log);
        let f = r.expect_err("a three-frame allocator cannot complete the self-test");
        assert_eq!(f.stage, Stage::Map4k);
        assert!(
            !log.contains(&"map-4k"),
            "no success was reported for the failed stage"
        );
    });
}

#[test]
fn frames_outside_the_window_fail_at_creation() {
    on_big_stack(|| {
        // The window covers only the upper half of the allocator's range, so the
        // lowest (first handed out) frame lies outside it.
        let mut mem = host_window(8);
        let mut allocator = FrameAllocator::<32, 64>::new();
        allocator
            .add_range(FrameRange::new(PHYS, 16).unwrap())
            .unwrap();
        let window_phys = PHYS + 8 * 4096;
        // SAFETY: `mem` is a live, aligned, writable buffer for the window at `window_phys`.
        let window = unsafe { Window::new(window_phys, 8 * 4096, mem.as_mut_ptr().cast()) };
        let mut log = Vec::new();
        let r = run::<32, 64, 16, 24>(&mut allocator, &window, CFG, 1, &mut |s: Stage| {
            log.push(s.name())
        });
        let f = r.expect_err("frames outside the window must not be accepted");
        assert_eq!(f.stage, Stage::Root);
        assert!(!log.contains(&"root"));
        assert_eq!(
            allocator.allocated_pages(),
            0,
            "the failed creation returned its frame"
        );
        allocator.audit().unwrap();
    });
}

#[test]
fn invalid_window_is_reported() {
    on_big_stack(|| {
        let mut allocator = FrameAllocator::<32, 64>::new();
        allocator
            .add_range(FrameRange::new(PHYS, 16).unwrap())
            .unwrap();
        // SAFETY: a null window is never dereferenced: `MappedPhysicalWindow::new`
        // rejects it before any access, which is exactly what this test checks.
        let window = unsafe { Window::new(PHYS, 16 * 4096, core::ptr::null_mut()) };
        let r = run::<32, 64, 16, 24>(&mut allocator, &window, CFG, 1, &mut |_| {});
        assert_eq!(r.unwrap_err().stage, Stage::CreateFailures);
        assert_eq!(allocator.allocated_pages(), 0);
    });
}

#[test]
fn nx_unsupported_configuration_is_reported_rather_than_faked() {
    on_big_stack(|| {
        let mut mem = host_window(64);
        let mut log = Vec::new();
        let (r, allocator) =
            run_profile::<16, 24>(&mut mem, 64, VmConfig::new(false, 52), &mut log);
        let f = r.expect_err("without NX the non-executable mappings cannot be built");
        assert_eq!(
            f.stage,
            Stage::Map4k,
            "the kernel fault build relies on this stage"
        );
        assert!(!log.contains(&"map-4k"));
        assert!(log.contains(&"root"), "earlier stages still pass honestly");
        let _ = allocator;
    });
}
