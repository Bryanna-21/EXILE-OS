# J1 Preflight and Reconciled Baseline

- Current `main`: `a57853f8dc53e0aaae5d86441e81685e29a9d7cd`.
- I1 integration: merged by PR #114 (`a57853f8dc53e0aaae5d86441e81685e29a9d7cd`).
- I1 source of truth: `ExileKernel/src/i1/` on current main.
- G3 vector pool and policy: `ExileKernel/src/g3/interrupt.rs` and `g3/policy.rs`.

The ZIP's original baseline (`021e18938405e482b75085c998002faa52955104`) predates
the I1 merge and is not the integration base for this branch. J1 is applied directly
to current main. No I1 source import or I1 rebase is required.

Current-main H1/H2/H3/H4/H5, SMP and U-series files are retained. `Kernel/` is
protected. J1 remains opt-in and metadata-only; the default boot path is unchanged.
