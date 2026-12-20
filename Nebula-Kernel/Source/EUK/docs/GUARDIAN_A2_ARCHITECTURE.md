# GUARDIAN A2 — Runtime Trust Enforcement and Integrity Monitoring

Status: implemented, dormant, opt-in. Nothing in `kernel.rs`, the Multiboot
path, the UEFI path or the default build declares or calls A2.

A2 takes the boot-trust result produced by A1 and keeps watching registered
memory regions at runtime. It answers one question per region: *is this region
still what it was baselined as, and may it be relied upon?*

## 1. Module map (`Nebula-Kernel/Source/EUK/src/guardian_a2/`)

| File | Role |
|---|---|
| `types.rs` | `RegionId` (nonzero), `Generation`, `Digest256`, capacity constants |
| `error.rs` | `A2Error`: typed, stably numbered (1..=36) |
| `permissions.rs` | `Permissions` (validated; W^X unrepresentable), `raw_is_wx` |
| `boundary.rs` | `Boundary`: page aligned, bounded, checked arithmetic, overlap test |
| `region.rs` | `RegionKind`, `Lifecycle`, `RegionSpec` (kind/permission/lifecycle rules) |
| `registry.rs` | A: bounded registry, 32 slots, deterministic lookup, seal |
| `hash.rs` | content digest and region-bound binding digest (reuses A1 SHA-256) |
| `measurement.rs` | B: `MemoryView` trait and allocation-free `measure` |
| `baseline.rs` | B: baselines, compare-and-swap staged updates |
| `trust_state.rs` | C: `RegionTrust`, `Reason`, `TrustRecord` |
| `transitions.rs` | C: the complete transition table and `apply` |
| `policy.rs` | D: `EnforcementMode`, `Violation`, deterministic `Policy::respond` |
| `enforcement.rs` | D: `decide_access` table |
| `event.rs`, `journal.rs` | E: bounded journal, severities, retention rule |
| `handoff.rs` | G: `A1Evidence`, `validate_evidence`, `Grant` |
| `monitor.rs` | H: `Monitor` ties everything together behind an activation gate |
| `snapshot.rs` | consistent snapshots and fingerprints |
| `audit.rs` | read-only cross-module invariant check |
| `host_adapter.rs`, `tests.rs` | test-only (`#[cfg(test)]`), never production |

Production code uses only `core` and A1's public API: no heap, no `std`, no
external crates, no `unsafe`, no `unwrap`/`expect`/`panic!`, no unbounded
loops (every loop is bounded by a fixed capacity).

## 2. A1 to A2 handoff (requirement G)

```
A1 BootTrustSession --A1Evidence::from_session--> A1Evidence
A1Evidence --validate_evidence(ev, allow_restricted)--> Grant
Monitor::activate(Grant)
```

* `A1Evidence` is extracted with A1's public API only (`state()`,
  `log().verify_chain()`, `log().chain_head()`, the logged events). Its fields
  are private: production callers cannot fabricate a `Verified` summary. The
  adapter binds a verified result to a measured digest for the same image identity.
* `validate_evidence` is pure and is the only producer of a `Grant`
  (its fields are private). Synthetic `A1Evidence` construction is compiled
  only under `cfg(test)`. It accepts exactly:
  * `Verified` with an intact chain, a logged `Verified` result and a measured
    digest, giving `GrantLevel::Verified`;
  * `Restricted` with an intact chain and no verified result, **only** when the
    caller sets `allow_restricted`, giving `GrantLevel::Restricted`.
  Every other A1 state, a broken chain, or inconsistent evidence is refused.
* A `Restricted` grant sets a trust **ceiling**: regions get a baseline and are
  monitored, but they stop at `Degraded` and can never become `Trusted`.
* The grant carries A1's chain head (journaled at activation). It does **not**
  claim the bytes in memory equal the verified image file: A1 hashes the image
  file, A2 hashes loaded regions.
* A1 is unchanged and independently validatable (`test_guardian_a1.py`).

## 3. Lifecycle

1. `Monitor::new(mode)` is `Dormant`. Regions can be registered (each starts
   `Pending`). Measuring, baselining, updating and observing all return
   `NotActivated`; `decide_access` returns `Deny`.
2. `activate(grant)` seals the registry (no later registration), records the
   grant, and moves to `Active`. It happens once.
3. `establish_baseline` measures a `Pending` region and stores its baseline:
   `Trusted` under a Verified grant, `Degraded` under a Restricted one.
4. `verify` / `verify_all` re-measure `Trusted`/`Degraded` regions;
   `observe_permissions` compares observed page-table bits with the
   registration.

## 4. Measurement (requirement B)

`binding = SHA-256(domain || id || kind || perms || start || len || SHA-256(bytes))`
with domain `EUK-A2-REGION-V1`. Identical bytes in a different region, address
or permission set therefore never share a baseline value. A view that returns a
slice of the wrong length, or cannot read, yields `MeasurementUnavailable`; it
is never a match. Comparison uses A1's constant-time `ct_eq_bytes`.

Updates are a two-step compare-and-swap, which separates an **expected
lifecycle update** from an **unauthorised modification**:

1. `authorize_update(ticket)` needs the *current* baseline value (so a caller
   that does not know it cannot replace it), the region must be `Updatable` and
   `Trusted`, and it records the exact expected next value.
2. Memory is changed. The next `verify` that measures exactly the staged value
   commits it (generation + 1). Any other change is `Compromised`.

Executable regions cannot be `Updatable`; text replacement is a new image that
A1 must verify.

## 5. Trust states (requirement C)

States: `Unregistered, Pending, Trusted, Degraded, Compromised, Revoked`.

Legal transitions (everything else is `IllegalTransition`):

```
Unregistered -> Pending
Pending      -> Trusted | Degraded | Compromised | Revoked
Trusted      -> Degraded | Compromised | Revoked
Degraded     -> Trusted | Compromised | Revoked
Compromised  -> Revoked
Revoked      -> (none)
```

`Compromised` never returns to `Trusted`: its only exit is `Revoked`, and
re-measuring a restored region does not restore it. Each transition increments
a generation and records a `Reason`. At the (unreachable) generation maximum
only moves into `Compromised`/`Revoked` are still accepted, so an integrity
failure can always be recorded while no further trust can be granted.

## 6. Policy and enforcement (requirement D)

| Mode | Violation response | Pending/Degraded access | Compromised/Revoked access |
|---|---|---|---|
| `Enforce` | state change + escalate | denied | denied |
| `AuditOnly` | state change, no escalate | allowed, audited | denied |

* A modification or permission drift always moves the region to `Compromised`
  in both modes; audit-only changes only the escalation flag and the
  tolerance for not-yet-confirmed states.
* `Policy::respond` is a pure function of (mode, violation).
* Relaxing to `AuditOnly` is refused while any region is `Compromised`
  (`PolicyChangeDenied`), so a policy change cannot be used to bypass trust
  state. Every change and every denial is journaled.

## 7. Journal (requirement E)

64 events, no allocation. Each event has a sequence number (assigned only to
stored events, never wraps), a kind, a severity, an optional region, a
generation and a detail word.

Retention rule: when full, the oldest *evictable* event is dropped. An event is
evictable if it is not `Critical`, or is `Critical` and has been acknowledged.
If every stored event is an unread `Critical` event, the new event is
**refused** (`JournalFull`) and `refused` is incremented. Evictions are also
counted. Inspection (`iter`, `get_by_seq`, `len`, `evicted`, `refused`,
`unread_critical`) is read-only; the only mutation is the monotonic
`acknowledge_through`.

## 8. Failure handling (requirement H)

* **State is truth, the journal is evidence.** A state change is applied
  before it is journaled, so a full journal cannot hide a violation.
* If a `Critical` event cannot be journaled the operation returns
  `Err(JournalFull)` and sets a sticky `journal_fault`; in `Enforce` mode a
  journal fault denies all access.
* Registry exhaustion returns `RegistryFull`; invalid measurements degrade the
  region; compromised regions are denied and never restored.
* `verify_all` visits every region even after an error and reports
  `first_error`; a non-`None` value is not a clean sweep.
* No fallback converts an integrity failure into success.

## 9. Invariants

These are enforced by types, by the code paths above, by `audit::check`
(read-only, reports which invariant failed) and by the tests.

* **I1** A region id is nonzero and unique; no two regions overlap.
* **I2** No registered region is writable and executable; permissions match the
  region kind.
* **I3** A region is `Trusted` only if a baseline exists, the monitor is
  `Active`, and the grant is `Verified`.
* **I4** `Compromised` has no staged update and never returns to `Trusted`.
* **I5** `Revoked` is final.
* **I6** Generations only increase.
* **I7** Journal sequence numbers are strictly increasing and below
  `next_seq`; an unread `Critical` event is never overwritten.
* **I8** A dormant monitor has no `Trusted`, `Degraded` or `Compromised` region.
* **I9** `Active` if and only if a grant is present.
* **I10** `Compromised`, `Revoked` and `Unregistered` regions are denied in
  every mode.

## 10. Opt-in integration

Nothing to do for the default build: A2 is not declared by any boot-path
file. A future activation change would, in a separate reviewed change,
declare `mod guardian_a2;`, build an `A1Evidence` from the boot session,
call `validate_evidence`, register regions, call `activate`, and provide a
production `MemoryView`. That wiring is intentionally absent here.

## 11. Known limits

See `GUARDIAN_A2_THREAT_MODEL.md` (what A2 does not defend against) and
`GUARDIAN_A2_VERIFICATION.md` (what was and was not run).
