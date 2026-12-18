//! F3 hardening: exhaustive fault sweep and a randomized model check, both over the
//! real allocator, real lease adapter, real mapped-window backend and `PageTableVm`
//! on a host heap window. Host/model-level evidence only.
use crate::e3::vm::{
    mission_f::hw_selftest::{Vm, parts, ro, rw, rx},
    space::{MapOwnership, VmError, VmHealth},
};
use crate::e3::vm::{
    mission_f::{
        fault_sweep::{self, SweepPoint},
        hw_selftest::{Ctx, Stage, Window},
    },
    space::VmConfig,
};
use crate::frame_alloc::{FrameAllocator, FrameRange};
use crate::page_perms::Perms;
use std::collections::BTreeMap;
extern crate std;
use std::{boxed::Box, vec::Vec};

#[repr(align(4096))]
#[allow(dead_code)] // backing storage: only reached through the raw window pointer
struct Page([u8; 4096]);

const PHYS: u64 = 0x0200_0000;
const CFG: VmConfig = VmConfig::new(true, 52);

fn on_big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap()
}

fn sweep<const K: usize, const M: usize>(stride: usize) -> fault_sweep::SweepReport {
    let mut mem: Box<[Page]> = (0..64).map(|_| Page([0xAA; 4096])).collect();
    let mut allocator = FrameAllocator::<32, 64>::new();
    allocator
        .add_range(FrameRange::new(PHYS, 64).unwrap())
        .unwrap();
    // SAFETY: `mem` is a live, page-aligned, writable buffer for the window at `PHYS`
    // that nothing else touches during the call.
    let window = unsafe { Window::new(PHYS, 64 * 4096, mem.as_mut_ptr().cast()) };
    let mut ctx = Ctx {
        checks: 0,
        stage: Stage::Sweep,
    };
    let mut last = SweepPoint::none();
    let r = fault_sweep::run::<32, 64, K, M>(
        &mut allocator,
        &window,
        CFG,
        0,
        &mut ctx,
        stride,
        &mut last,
    );
    let report = match r {
        Ok(r) => r,
        Err(f) => panic!("sweep failed at {last:?}: {f:?}"),
    };
    assert_eq!(allocator.allocated_pages(), 0);
    allocator.audit().unwrap();
    report
}

#[test]
fn every_fault_point_leaves_a_sound_recoverable_address_space() {
    on_big_stack(|| {
        let r = sweep::<16, 24>(1);
        assert!(r.calls.iter().all(|c| *c > 0), "{:?}", r.calls);
        assert_eq!(r.runs, 1 + 2 * r.points);
        assert_eq!(r.points as usize, r.calls.iter().sum::<usize>());
        assert!(r.points >= 90, "only {} injection points", r.points);
        std::println!("fault sweep: {r:?}");
    });
}

#[test]
fn a_sampled_sweep_visits_a_strict_subset() {
    on_big_stack(|| {
        let full = sweep::<16, 24>(1);
        let sampled = sweep::<16, 24>(3);
        assert!(sampled.points < full.points && sampled.points > 0);
        assert_eq!(sampled.calls, full.calls, "same workload, same call counts");
    });
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const SLOTS: u64 = 12;
fn va(s: u64) -> u64 {
    (s / 4) * 0x4000_0000 + (s % 4) * 0x20_0000 + 0x20_0000
}
fn pa(s: u64) -> u64 {
    0x8000_0000 + s * 0x1000
}

/// Deterministic random operations (map / unmap / protect) with random single-shot
/// faults in the allocator, backend-write, release and TLB channels, compared after
/// every step against an independent reference model. A failed operation must leave
/// exactly the previous model state once `recover` has run; a successful one must
/// show exactly the new state. Table frames must always return to the allocator.
fn model_run(seed: u64, steps: usize) {
    let mut mem: Box<[Page]> = (0..64).map(|_| Page([0; 4096])).collect();
    let mut allocator = FrameAllocator::<32, 64>::new();
    allocator
        .add_range(FrameRange::new(PHYS, 64).unwrap())
        .unwrap();
    // SAFETY: `mem` is a live, page-aligned, writable buffer for the window at `PHYS`.
    let window = unsafe { Window::new(PHYS, 64 * 4096, mem.as_mut_ptr().cast()) };
    let mut ctx = Ctx {
        checks: 0,
        stage: Stage::Sweep,
    };
    {
        let (f, b, t) = parts::<32, 64, 32>(&mut allocator, &window, &mut ctx).unwrap();
        let mut vm = Vm::<32, 64, 32, 24>::new(f, b, t, CFG).unwrap();
        let mut model: BTreeMap<u64, Perms> = BTreeMap::new();
        let mut rng = Rng(seed | 1);
        let (mut failures, mut protects) = (0u32, 0u32);
        for _ in 0..steps {
            let s = rng.below(SLOTS);
            let kind = rng.below(3);
            let want = match rng.below(3) {
                0 => ro(true),
                1 => rw(true),
                _ => rx(true),
            };
            let fault = rng.below(5) == 0;
            if fault {
                match rng.below(4) {
                    0 => vm.store.frames_mut().fail_allocate.arm(0, 1),
                    1 => vm.backend_mut().fail_write.arm(rng.below(4) as usize, 1),
                    2 => vm.store.frames_mut().fail_release.arm(0, 1),
                    _ => vm.tlb_mut().fail.arm(0, 1),
                }
            }
            let before = model.clone();
            let result = match kind {
                0 => vm
                    .map_4k(va(s), pa(s), want, MapOwnership::Borrowed)
                    .map(|()| {
                        model.insert(s, want);
                    }),
                1 => {
                    let r = vm.unmap_4k(va(s));
                    // `Table` is reported AFTER the commit point: the mapping is gone and
                    // only table-frame release is pending (health == CleanupPending).
                    if matches!(r, Ok(_) | Err(VmError::Table)) {
                        model.remove(&s);
                    }
                    r.map(|_| ())
                }
                _ => vm.protect_4k(va(s), want).map(|_| {
                    if let Some(p) = model.get_mut(&s) {
                        *p = want;
                    }
                    protects += 1;
                }),
            };
            // Disarm anything that did not fire, then bring the VM back to health.
            vm.store.frames_mut().fail_allocate.disarm();
            vm.store.frames_mut().fail_release.disarm();
            vm.backend_mut().fail_write.disarm();
            vm.tlb_mut().fail.disarm();
            if result.is_err() {
                failures += 1;
                if !(kind == 1 && result == Err(VmError::Table)) {
                    model = before;
                }
            }
            if vm.health() != VmHealth::Healthy {
                vm.recover().unwrap();
            }
            assert_eq!(vm.health(), VmHealth::Healthy, "seed {seed}");
            for t in 0..SLOTS {
                match (model.get(&t), vm.translate(va(t))) {
                    (Some(p), Ok(tr)) => {
                        assert_eq!(
                            (tr.physical, tr.permissions),
                            (pa(t), *p),
                            "seed {seed} slot {t}"
                        )
                    }
                    (None, Err(_)) => {}
                    (m, r) => panic!("seed {seed} slot {t}: model {m:?} vm {r:?}"),
                }
            }
            assert_eq!(vm.mappings().count(), model.len(), "seed {seed}");
            vm.audit().unwrap();
        }
        // Tear down: unmap what is left, then free every table.
        for t in model.keys().copied().collect::<Vec<_>>() {
            vm.unmap_4k(va(t)).unwrap();
        }
        vm.teardown().unwrap();
        assert!(
            failures > 0 && protects > 0,
            "seed {seed}: workload exercised nothing"
        );
    }
    assert_eq!(
        allocator.allocated_pages(),
        0,
        "seed {seed}: table frame leaked"
    );
    allocator.audit().unwrap();
}

#[test]
fn randomized_operations_with_faults_match_a_reference_model() {
    on_big_stack(|| {
        for seed in 1..=24u64 {
            model_run(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15), 300);
        }
    });
}
