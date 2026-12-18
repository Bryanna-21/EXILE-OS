//! Randomized reference-model check of mixed 2 MiB and 4 KiB operations with injected
//! faults in every channel (frame allocation, lease validation, backend zero/write/
//! release, TLB). An independent model predicts the legal outcome of every operation:
//! an operation the model forbids must fail and change nothing; an operation that
//! fails must change nothing (after `recover`); one that succeeds must produce exactly
//! the modelled state. Table frames must always return to the frame source.
//! Host/model-level evidence only.
extern crate std;
use super::{Vm, vm};
use crate::e3::vm::space::{MapOwnership, VmError, VmHealth};
use crate::page_perms::Perms;
use std::collections::BTreeMap;
use std::vec::Vec;

const SLOTS: u64 = 6;
const PAGES: usize = 512;

fn perm(kind: u64) -> Perms {
    Perms {
        read: true,
        write: kind == 1,
        execute: kind == 2,
        user: true,
    }
}
fn va(s: u64) -> u64 {
    0x4000_0000 * (s / 3 + 1) + (s % 3) * 0x20_0000
}
fn pa(s: u64) -> u64 {
    0x1_0000_0000 + s * 0x20_0000
}

#[derive(Clone, PartialEq, Debug)]
enum Slot {
    Empty,
    Huge(Perms),
    Small(BTreeMap<usize, Perms>),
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

fn record_count(model: &[Slot]) -> usize {
    model
        .iter()
        .map(|s| match s {
            Slot::Empty => 0,
            Slot::Huge(_) => 1,
            Slot::Small(m) => m.len(),
        })
        .sum()
}

fn check(vm: &Vm, model: &[Slot], seed: u64, step: usize) {
    assert_eq!(vm.health(), VmHealth::Healthy, "seed {seed} step {step}");
    for (s, slot) in model.iter().enumerate() {
        let s = s as u64;
        let probe = |p: usize| vm.translate(va(s) + (p as u64) * 4096 + 0x123);
        match slot {
            Slot::Empty => {
                for p in [0usize, 1, 255, 511] {
                    assert!(
                        probe(p).is_err(),
                        "seed {seed} step {step} slot {s} page {p}"
                    );
                }
            }
            Slot::Huge(perms) => {
                for p in [0usize, 1, 255, 511] {
                    let t = probe(p).unwrap_or_else(|e| {
                        panic!("seed {seed} step {step} slot {s} page {p}: {e:?}")
                    });
                    assert_eq!(
                        (t.physical, t.permissions),
                        (pa(s) + (p as u64) * 4096 + 0x123, *perms),
                        "seed {seed} step {step} slot {s} page {p}"
                    );
                }
            }
            Slot::Small(pages) => {
                for p in 0..PAGES {
                    match (pages.get(&p), probe(p)) {
                        (Some(perms), Ok(t)) => assert_eq!(
                            (t.physical, t.permissions),
                            (pa(s) + (p as u64) * 4096 + 0x123, *perms),
                            "seed {seed} step {step} slot {s} page {p}"
                        ),
                        (None, Err(_)) => {}
                        (m, r) => panic!(
                            "seed {seed} step {step} slot {s} page {p}: model {m:?} vm {r:?}"
                        ),
                    }
                }
            }
        }
    }
    assert_eq!(
        vm.mappings().count(),
        record_count(model),
        "seed {seed} step {step}"
    );
    vm.audit()
        .unwrap_or_else(|e| panic!("seed {seed} step {step}: audit {e:?}"));
    assert_eq!(
        vm.store.live(),
        vm.store.frames().live(),
        "seed {seed} step {step}: table store vs frame source"
    );
    assert_eq!(
        vm.backend.table_count(),
        vm.store.live(),
        "seed {seed} step {step}: backend registrations"
    );
}

fn run(seed: u64, steps: usize) -> (u32, u32) {
    let mut vm = vm();
    let mut model = std::vec![Slot::Empty; SLOTS as usize];
    let mut rng = Rng(seed | 1);
    let (mut failures, mut successes) = (0u32, 0u32);
    for step in 0..steps {
        let s = rng.below(SLOTS);
        let si = s as usize;
        let kind = rng.below(6);
        let want = perm(rng.below(3));
        // Small-page operations stay inside a few pages so slots empty out again and
        // intermediate-table pruning is exercised.
        let page = [0usize, 1, 2, 255, 511][rng.below(5) as usize];
        let page_va = va(s) + (page as u64) * 4096;
        let page_pa = pa(s) + (page as u64) * 4096;
        let fault = rng.below(4) == 0;
        if fault {
            match rng.below(6) {
                0 => vm
                    .store
                    .frames_mut()
                    .fail_allocations(rng.below(3) as usize, 1),
                1 => vm
                    .store
                    .frames()
                    .reject_validations(rng.below(3) as usize, 1),
                2 => vm.backend.fail_zeroes(rng.below(3) as usize, 1),
                3 => vm.backend.fail_writes(rng.below(6) as usize, 1),
                4 => {
                    vm.store.frames_mut().fail_next_releases(1);
                    vm.backend.fail_releases(0, 1);
                }
                _ => vm.tlb_mut().fail = true,
            }
        }
        let before = model.clone();
        // What the model allows, and the state it would produce.
        let mut next: Option<Slot> = None;
        let mut committed_error = false; // unmap may report `Table` AFTER committing
        let result: Result<(), VmError> = match kind {
            0 => {
                if model[si] == Slot::Empty {
                    next = Some(Slot::Huge(want));
                }
                vm.map_2m_borrowed(va(s), pa(s), want)
            }
            1 => {
                if matches!(model[si], Slot::Huge(_)) {
                    next = Some(Slot::Empty);
                    committed_error = true;
                }
                vm.unmap_2m(va(s)).map(|_| ())
            }
            2 => {
                if let Slot::Huge(p) = model[si] {
                    next = Some(Slot::Small((0..PAGES).map(|i| (i, p)).collect()));
                }
                vm.split_2m(va(s))
            }
            3 => {
                match &model[si] {
                    Slot::Empty => next = Some(Slot::Small(BTreeMap::from([(page, want)]))),
                    Slot::Small(m) if !m.contains_key(&page) => {
                        let mut m = m.clone();
                        m.insert(page, want);
                        next = Some(Slot::Small(m));
                    }
                    _ => {}
                }
                vm.map_4k(page_va, page_pa, want, MapOwnership::Borrowed)
            }
            4 => {
                if let Slot::Small(m) = &model[si] {
                    if m.contains_key(&page) {
                        let mut m = m.clone();
                        m.remove(&page);
                        next = Some(if m.is_empty() {
                            Slot::Empty
                        } else {
                            Slot::Small(m)
                        });
                        committed_error = true;
                    }
                }
                vm.unmap_4k(page_va).map(|_| ())
            }
            _ => {
                if let Slot::Small(m) = &model[si] {
                    if m.contains_key(&page) {
                        let mut m = m.clone();
                        m.insert(page, want);
                        next = Some(Slot::Small(m));
                    }
                }
                vm.protect_4k(page_va, want).map(|_| ())
            }
        };
        vm.store.frames_mut().fail_allocations(0, 0);
        vm.store.frames().reject_validations(0, 0);
        vm.store.frames_mut().fail_next_releases(0);
        vm.backend.clear_failures();
        vm.tlb_mut().fail = false;
        vm.tlb_mut().len = 0;

        match (&result, next) {
            (Ok(()), Some(n)) => {
                model[si] = n;
                successes += 1;
            }
            (Ok(()), None) => panic!(
                "seed {seed} step {step}: op {kind} on slot {s} succeeded though the model forbids it ({:?})",
                before[si]
            ),
            (Err(e), Some(n)) => {
                failures += 1;
                // Unmap reports `Table` after its commit point: the mapping is gone and
                // only table-frame release is pending. Adopt that only if the VM agrees.
                if committed_error && *e == VmError::Table {
                    let gone = vm
                        .translate(if kind == 1 { va(s) } else { page_va })
                        .is_err();
                    if gone {
                        model[si] = n;
                    }
                } else if !fault && *e != VmError::Capacity {
                    panic!("seed {seed} step {step}: op {kind} failed without a fault: {e:?}");
                }
            }
            (Err(_), None) => failures += 1,
        }
        if vm.health() != VmHealth::Healthy {
            vm.recover()
                .unwrap_or_else(|e| panic!("seed {seed} step {step}: recover failed {e:?}"));
        }
        check(&vm, &model, seed, step);
    }
    // Tear down: unmap what is left, then free every table, then prove nothing leaked.
    for (s, slot) in model.clone().iter().enumerate() {
        let s = s as u64;
        match slot {
            Slot::Empty => {}
            Slot::Huge(_) => {
                vm.tlb_mut().len = 0; // MockTlb stops recording after 64 events
                vm.unmap_2m(va(s)).unwrap();
            }
            Slot::Small(m) => {
                for p in m.keys() {
                    vm.tlb_mut().len = 0; // MockTlb stops recording after 64 events
                    vm.unmap_4k(va(s) + (*p as u64) * 4096).unwrap();
                }
            }
        }
    }
    vm.teardown().unwrap();
    assert_eq!(
        vm.store.frames().live(),
        0,
        "seed {seed}: table frame leaked"
    );
    assert_eq!(
        vm.backend.table_count(),
        0,
        "seed {seed}: backend registration leaked"
    );
    (failures, successes)
}

#[test]
fn randomized_huge_and_small_operations_with_faults_match_a_reference_model() {
    let big = std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let mut totals: Vec<(u32, u32)> = Vec::new();
            for seed in 1..=10u64 {
                totals.push(run(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15), 160));
            }
            totals
        })
        .unwrap()
        .join()
        .unwrap();
    let failures: u32 = totals_sum(&big, true);
    let successes: u32 = totals_sum(&big, false);
    assert!(
        failures > 20,
        "workload injected too few failures: {failures}"
    );
    assert!(
        successes > 100,
        "workload committed too few operations: {successes}"
    );
}

fn totals_sum(v: &[(u32, u32)], failures: bool) -> u32 {
    v.iter().map(|t| if failures { t.0 } else { t.1 }).sum()
}
