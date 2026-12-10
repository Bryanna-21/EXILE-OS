# H5 implementation report

H5 implements a bounded, explicitly driven pressure coordinator using the repository's actual H3 `statistics`, `plan`, `policy`, `reclaim`, and `audit` interfaces. It does not duplicate pressure classification, ownership validation, or reclamation.

The coordinator validates sample freshness and monotonicity, applies immediate escalation and configurable hysteretic recovery, coalesces duplicate sequences, rate-limits work, enforces per-pressure budgets, stops on the first H3 error, backs off after repeated failures, and exposes bounded telemetry.

The worker component is a lifecycle state machine only. No scheduler/thread API was inferred. H5 is opt-in and dormant unless explicitly started by a caller. H4 teardown remains separately opt-in and D5 remains deferred.

See `H5_BUILD_VALIDATION.md` for evidence status. Source delivery is not a claim of successful Rust compilation, QEMU boot, SMP execution, or hardware validation.
