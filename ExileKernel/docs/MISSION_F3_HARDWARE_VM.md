# Mission F3 — Hardware-backed (inactive) virtual memory integration

Overlay base: branch `euk/mission-f3-hardware-vm` at commit
`0f0be5e85b44b282ce8c539652666809c29b1176`. The F3 branch was originally cut from
`euk/mission-f-virtual-memory` at `0f6187ee5c7dd298a2a6e38c995032b23d2cd6ec`.
This 20-file completion overlay itself has not been committed, pushed or merged.

## What F3 adds

| Area | File | Purpose |
|---|---|---|
| Heap verification | `src/heap.rs` (tests), `src/heap_backing.rs` (tests) | Alignment sweep, checkerboard fragmentation/coalescing, free-list exhaustion (state unchanged), realloc shrink/same/stale-token, failed grow keeps data, corruption detection; `IdentityMapper` bounds/overflow, `release_uninitialized`, double release, page-count overflow, `RollbackFailed` returning the retained token. |
| Frame source | `e3/vm/frame_source.rs` | `AllocatorFrameSource::live()` (outstanding leases) + test. |
| TLB | `mission_f/inactive_tlb.rs` | `InactiveRootTlb<N>`: `TlbInvalidator` that only *records* into `DeferredTlb`. Never executes `invlpg`, never touches CR3, no cross-CPU shootdown. `LocalTlb` is deliberately NOT used because its bare-metal `invalidate_all` rewrites CR3. |
| Fault injection | `mission_f/fault_inject.rs` | `InjectFrames`, `InjectBackend`, `InjectTlb`, `Countdown`: deterministic failures raised *before* the wrapped object is touched. |
| Engine | `mission_f/hw_selftest.rs` | One engine over the real `FrameAllocator` + `AllocatorFrameSource` + `MappedWindowBackend` + `PageTableVm`; includes an independent software page walk through the raw window and volatile data-frame read-back. |
| Host evidence | `mission_f/tests/{hw_selftest,integration}.rs` | Full profile (M=520, includes 2 MiB split), kernel profile (M=24), pre-existing allocations preserved, exhausted allocator, frames outside window, invalid window, no-NX configuration, real-component lifecycle/rollback tests. |
| Kernel hook | `src/vm_selftest.rs`, `src/kernel.rs` | Opt-in (`cfg euk_vm_selftest`) self-test after "kernel heap ready"; reads (never writes) CR3 before/after. |
| Build/test | `scripts/build.py`, `boot_test.py`, `test.py`, `mission_f_check.py` | `--vm-selftest`, `--vm-selftest-fault`; QEMU cases for `pc` and `q35`; F3 listed-test guard; static scan forbids CR3 writes, `invlpg`, `invpcid`, `wrmsr`, `lgdt/lidt` in the model and hook. |

The default boot path is unchanged: the hook and module exist only under `cfg(euk_vm_selftest)`.

## Engine stages

create-failures (root alloc fail; registration + release fail → obligation recorded → retry; lease rejected) →
root (real allocator frame, in window, all 512 entries zero over dirty memory) →
map-4k (translate + independent raw walk: W/U/NX bits) → map-2m (PS leaf) →
split (only when M ≥ 513) → unmap (pruned tables returned; TLB coverage of the unmapped page asserted) → protect (rw→ro→rx via `protect_4k`; hardware
leaf bits; `check_access` matrix; no-op; refusals; TLB-failure rollback; write failure; double failure → Poisoned → `recover`) → policy (W^X, empty perms, alignment,
non-canonical, user/supervisor vs half, null page, physical limit, guard, overlap, duplicate) →
owned-frames (real memory write/read, double release, stale lease, wrong-address lease, teardown refused
while mapped or while a data frame is owned, nothing reclaimed by a refused teardown) → teardown
(allocator back to baseline, registrations 0, ledger invariants, second teardown refused, invalidation
recorded) → injected-failures (I1–I9: allocation, mid-chain allocation, rollback-write failure → Poisoned
with reachable frames retained then `recover`, detached release failure → CleanupPending, unregistration
failure, lease rejection, registration failure, invalidation failure, teardown flush failure) →
fault-sweep (see below). Kernel profile: 11 stages (no split); host full profile: 12.

## F3 hardening batch

* `protect_4k` (`vm/protect.rs`): permission change on a 4 KiB leaf. Write-ahead obligation, then a local page
  invalidation; a failed invalidation rolls the leaf back (or leaves the VM Poisoned with the obligation
  recorded; `recover` finishes it). Identical permissions are a verified no-op with no invalidation. W^X,
  empty permissions, user/supervisor class change, huge leaves and NX-less CPUs are refused. `check_access`
  answers access questions from effective permissions.
* Alias guard: `map_4k`/`map_2m_borrowed` refuse any leaf whose target range contains one of the VM's own
  table frames (live or detached-but-unreleased) with `InvalidOwnership`.
* Scrub on release: `HardwareBackend::release_registration` zeroes the table frame before the registration
  is cleared, so a returned frame never carries stale entries.
* `DeferredTlb::covers`/`InactiveRootTlb::covers`: per-page coverage query (overflow degrades to full coverage).
* Fault sweep (`mission_f/fault_sweep.rs`): a 14-operation workload is run once to count calls on 7 channels
  (allocate, validate, frame release, register, write, unregister, TLB) and then once per (channel, call) in
  transient and persistent modes: 95 points, 191 runs, calls `[10,11,10,9,30,9,16]`. After every step: every
  reachable table frame is still owned (always); when healthy, ledgers, `audit` and `translate` agree with an
  independent raw page walk. Each run ends with recover, cleanup, teardown and an allocator-baseline check.
  The kernel runs stride 1 (all points); its QEMU runtime and stack use are unmeasured.
* Randomized model test (`tests/sweep_model.rs`): 24 seeds x 300 map/unmap/protect operations with random
  single-shot faults, compared to a reference model.
* `src/vm_selftest.rs` and this document were absent from base `0f0be5e8` although `kernel.rs` references the
  module; they are supplied here.

## Evidence actually obtained

| Gate | Result |
|---|---|
| Host tests, `scripts/test.py` (all suites; rustc 1.97.0, unpinned) | PASS |
| Heap + heap_backing in host and no_std `-D warnings` A2 gate | PASS (newly wired) |
| Host harness (Mission F incl. F3 hardening): 201 tests | PASS |
| `scripts/test.py` full run (flaky pre-existing `smp::ticket_lock::real_concurrency_counter_is_exact` failed in 2 of 4 runs, passed on retry) | PASS on retry |
| `scripts/test_f3_config.py` (flag wiring, default build has no F3, G1+F3 composes, no CR3 write/invlpg) | PASS |
| `scripts/mission_f_check.py` (incl. negative test with an injected `mov cr3`) | PASS / rejects as intended |
| `git diff --check`, rustfmt on changed files | clean |
| Host-target image builds: default, `--vm-selftest`, `+--vm-selftest-fault`, `+--test-exit` | link, check.py OK |
| **QEMU `pc`/`q35` runs (`boot_test.py`)** | **NOT RUN** (no QEMU, GRUB or xorriso here) |
| **Bare-metal target (`x86_64-unknown-none`) build** | **NOT RUN** (target not installed) |
| Pinned toolchain 1.91.1 | **NOT USED** (1.97.0) |

Host tests are model-level. They prove logic over a host heap window, not that the real identity map,
real frames, the kernel stack or serial output behave on hardware. Nothing in this mission is claimed
as hardware-validated. Run `python3 scripts/boot_test.py` where QEMU+GRUB exist; the F3 cases are at its end.

## Design notes and limits

* Kernel profile is small (K=16 tables/leases, M=24 mappings; VM ≈ 5.9 KiB) because the full-size VM
  (≈ 53 KiB) does not fit the 64 KiB boot stack. The 2 MiB split stage therefore runs only in host tests;
  the QEMU test asserts it is not claimed. Peak stack use in the kernel is unmeasured.
* The window is the bootstrap identity map from 16 MiB to 1 GiB, matching the allocator's ceiling and the
  heap's `IdentityMapper` premise. A frame outside it is refused, not dereferenced.
* Borrowed physical targets are never dereferenced; `PHYS_BITS = 36` is a software ceiling.
* The self-test requires NX (CPUID); without it the engine fails at map-4k rather than faking success.
* `unmap_4k` reports `Err(Table)` AFTER its commit point when releasing a pruned table fails: the mapping is
  already gone, health is CleanupPending and `recover` finishes the release. Callers must not treat that error
  as "nothing happened"; for an Owned mapping the returned `UnmappedPage` (and so the lease) is not delivered.
  Found by the randomized model test; existing F2/F3 tests assert this contract, so it is documented, not changed.
* Allocator fragmentation: a `FrameAllocator` with few free-list ranges can return `Capacity` when table frames
  are released scattered; the VM surfaces this as CleanupPending and `recover` retries. Tests use `<32,64>`.
* A failed check stops the engine and is reported; it does not clean up behind itself.
* Not done, by design: CR3 activation, user mode, SMP activation/shootdown, a global allocator, replacing
  bootstrap tables.

## Outstanding defects / dependencies

1. QEMU/hardware validation is pending (see above).
2. `frame_alloc` token generation can wrap (pre-existing; out of scope: allocator preserved).
3. `kernel.rs` prints `EUK: kernel heap ready\\n` with a literal backslash-n (pre-existing; default boot output left unchanged — the F3 QEMU test matches only the prefix).
4. `pub use` of `DeferredTlb`/`InactiveRootTlb` etc. produces unused-import warnings in the kernel crate (same class as pre-existing ones).
5. Kernel stack headroom of the self-test is unmeasured on real runs.
