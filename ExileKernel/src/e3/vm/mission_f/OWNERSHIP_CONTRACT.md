# TableStore / backend / VM ownership contract (Mission F2)

This replaces the earlier "required shape" note. Everything below is implemented and
covered by `mission_f/tests/*`; see `ROLLBACK_TEST_MATRIX.md` for the case list.

## Where a page-table frame can be
Every frame obtained from the `FrameSource` is recorded in exactly one place before any
fallible step can lose it:

| State | Where | Meaning |
|---|---|---|
| leased, not yet a table | `TableStore::pending` | cleanup obligation; set *before* lease validation and zeroing |
| `TableState::Registered` | `TableStore::records` | leased + registered with the backend |
| `TableState::BackendReleased` | `TableStore::records` | registration dropped; frame release still owed |
| detached, release owed | VM ledger `Obligation::Release(token)` | unreachable, waiting for flush/release |

A failure never forgets a frame: it leaves it in one of these states. Retrying is
idempotent (progress is remembered; a lease the source reports `Stale` on retry is
counted in `stale_discharged()` instead of being released twice).

## Backend contract
- `zero_table_owned(physical, lease)` is the only registration path the hardware backend
  accepts; raw `zero_table` is `OwnershipRequired`. The registration is published only
  after zeroing. A failed registration leaves the frame unregistered.
- `write_entry` failure must leave the entry unchanged.
- `release_table_checked` (new; default forwards to infallible `release_table`) reports
  failure and must not report success while the table is registered. `TableStore` calls
  it **before** returning the frame, so a failure keeps both registration and lease.
  `MappedWindowBackend` overrides it and reports `UnknownTable` for an unregistered frame.

## VM transaction ledger (`PageTableVm`)
Page-table writes are write-ahead: an `Obligation` is recorded when a table is allocated
(`Release`), when a link/leaf is written (`Write{from,to}`: how to undo/verify it) and
when a flush becomes necessary (`Flush`).
- Success -> `commit_transaction` clears the ledger. Failure -> `abort_transaction`
  runs `recover()` once and returns the original error **only if recovery verified a
  consistent pre-operation state**.
- `recover()` order: verified writes (read, write, read back) -> local full TLB flush ->
  releases. No frame is released before the flush that follows an unlink succeeded.
- Health: `Healthy`; `CleanupPending` (reachability known, frames owed; ops refuse with
  `CleanupPending`); `Poisoned` (reachability uncertain; ops refuse with `Poisoned`,
  teardown refuses until `recover()` succeeds).
- Unmap commit point: after links are detached and invalidated the mapping record is
  forgotten and detached tables become `Release` obligations. A failed release returns
  `Err(Table)` (never success) and leaves `CleanupPending`.
- `recover()` and `retry_pending_cleanup()` are idempotent; a healthy VM returns an
  empty report. `teardown()` completes owed cleanup first.

## Not provided
Invalidation is local-CPU only (`TlbInvalidator`). **No SMP TLB shootdown** is
implemented or tested here, and CR3 is never written.
