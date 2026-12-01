# EUK Mission F2 — Delivery report

Baseline: `main` e1bedaee1266a55b043c989334b89ac38471c01e (re-verified with `git ls-remote` at packaging time; unchanged). Work done in an isolated worktree (branch `euk/mission-f2`, uncommitted, not pushed). `main`, the user's repository, and Serenity's `Kernel/` were not touched. No CR3 write was added.

## What was implemented
**Table ownership (`table_store.rs`, `frame_source.rs`, `backend.rs`)**
- Frame leases are recorded as a pending cleanup obligation *before* validation/zeroing, so a failed lease validation can no longer leak a frame. Explicit ownership states: pending / `Registered` / `BackendReleased`.
- Release order is backend unregistration first, then frame; progress is remembered so retries are idempotent and never double-release. All pending/owned frames are attempted in `retry_pending` / `release_all` (first error returned).
- New `PageTableMemory::release_table_checked` (default-forwarding, so `DirectMapBackend` and other implementors are unaffected); `MappedWindowBackend` overrides it and reports an unregistered release instead of ignoring it. `write_entry` failure-leaves-entry-unchanged is now a documented contract.
- A lease the source reports `Stale` on retry is discharged and counted (`stale_discharged`), never released twice. Duplicate discards are rejected.

**VM transactions (`space.rs`, `map.rs`, `huge_page.rs`, `unmap.rs`)**
- Write-ahead recovery ledger (`Obligation::{Write, Flush, Release}`, capacity 16, max 8 per transaction). `map_4k`, `map_2m_borrowed`, `split_2m`, `unmap_4k`, `unmap_2m` record obligations as steps happen; any failure goes through `abort_transaction`, which runs `recover()` and reports the original error only if recovery verified a consistent state; otherwise the VM is `Poisoned` (reachability uncertain) or `CleanupPending` (frames owed).
- `recover()`: verified writes (read/write/read-back) -> local TLB flush -> releases. No table is released before a successful flush after an unlink. Idempotent; healthy VM returns an empty report. `teardown()` completes owed cleanup first and refuses a poisoned VM. New `VmError::CleanupPending`, `VmHealth`, `RecoveryReport`.
- Fixed: discarded `let _ =` release errors and lost rollback token lists in map/unmap/huge paths; the malformed-parent `?` that bypassed rollback in `map_2m`; unmap no longer reports success when a detached table is still unreleased (`Err(Table)`, ledger retained, `health()==CleanupPending`).
- `map_contiguous_borrowed`: if undoing a partial range fails, reports the VM's explicit state.

**Hardware / self-test** (`mission_f/hardware.rs`, `boot_selftest.rs`, `mod.rs`): registration/release errors propagate; SAFETY comments on the volatile accesses; boot self-test now verifies the address is really unmapped before reporting success and reports `CleanupFailed`/`StillMapped` honestly (previously hard-coded `mapping_count_after: 0`).

**Tests**: 7 new test modules (63 new tests + the two pre-existing orphan tests `inactive_tlb`/`root_policy`, now wired through `tests/mod.rs`). `scripts/test.py` now fails if any F2 module lists zero tests. Docs `OWNERSHIP_CONTRACT.md` and `ROLLBACK_TEST_MATRIX.md` rewritten to match the implementation.

Behaviour change to be aware of: after a failed 4 KiB/2 MiB unmap, *all* detached tables are now attempted (previously the first failure stopped the loop), so retained live-table counts are lower than the old test expected; the two existing tests were updated accordingly.

## Validation actually run (rustc 1.97.0, host target; `EUK_ALLOW_UNPINNED_RUSTC=1`)
| Command | Result |
|---|---|
| Mission F host harness (frame_alloc, virt_addr, page_perms, e3), `--test-threads=1`, `RUST_MIN_STACK=16777216` | 140 passed, 0 failed (baseline before changes: 75) |
| `python3 scripts/test.py` (full repo script, includes Mission F host tests and no_std `-D warnings` metadata compile of the Mission F modules) | exit 0, "MISSION F HOST TESTS AND no_std COMPILE CHECK PASSED"; F2 listed tests: table_store=13, map=12, huge_page=12, unmap=11, hardware=7, boot_selftest=8. (One earlier run failed `smp::ticket_lock::tests::real_concurrency_counter_is_exact` — a contention-timing test in untouched code on a 2-CPU host; the immediate rerun and the final run passed.) |
| `rustfmt --edition=2024 --check` on all changed Rust files | pass |
| `git diff --check` | pass |
| `EUK_ALLOW_UNPINNED_RUSTC=1 EUK_TARGET=host scripts/build.py` + `check.py` | pass (host-target link; not a bare-metal build) |
| Mutation spot-checks (5: ignore poison, validate-before-record, swallow backend release error, drop detached tokens, no-op control) | 4 mutations made tests fail (5, 5, 4, 17 failures); control passed |

## NOT RUN
- Pinned toolchain Rust 1.91.1: unavailable (environment has 1.97.0).
- `x86_64-unknown-none` no_std build: target not installed. The no_std check run is a host-target `--emit=metadata` compile with `#![no_std]` and `-D warnings`, as `scripts/test.py` defines it.
- QEMU / bare-metal boot / hardware: not available; no boot or hardware claim is made.
- Unsafe audit beyond reading: no new `unsafe` was added.

## Known limitations
- TLB invalidation is local-CPU only; **no SMP shootdown** is implemented or tested.
- If undoing a failed contiguous map itself fails, earlier pages of that range remain mapped (recorded, consistent) until the caller runs `recover()` and unmaps them.
- Recovery ledger capacity (16) is sized to the 8-obligation maximum; overflow is unreachable by construction and would permanently poison rather than lose an obligation (not exercised by a test).
- The paths are host-mock and host-heap-window tested only; behaviour of the real volatile window on hardware is untested.
