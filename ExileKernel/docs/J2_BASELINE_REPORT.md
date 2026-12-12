# J2 baseline report

Repository: `Bryanna-21/EXILE-OS`

Verified `main` HEAD at reconnaissance: `a34926b4ea4c7e4177184e71d9879b40a363df82`. J1 PR #115 is merged; merge commit and J1 dependency SHA: `a34926b4ea4c7e4177184e71d9879b40a363df82`. PR #115 head was `f11663ac65b0ceae49c26bd20403788e9ae22895`; the branch was merged, not a pending dependency.

IRQ implementation inspected: `ExileKernel/src/irq.rs` (`IrqTable::register`, `deregister`, `owner_of`, `in_flight`, `dispatch`). J1 implementation inspected: `src/j1/registry.rs`, `handle.rs`, `record.rs`, `vector_set.rs`, `identity.rs`, `policy.rs`, `planner.rs`, and J1 API/architecture/integration docs. G3 `src/g3/interrupt.rs` provides `VectorPool` and generation-qualified `VectorLease`; J2 preserves the complete lease identity in its records; G3 `policy.rs` authorizes `Operation::PlanInterrupt`. I1 `DeviceTable` remains J1's identity authority.

The IRQ table's `deregister` contract is synchronous on success: it unpublishes the handler, closes dispatch admission and boundedly waits for in-flight calls; on `Busy`, the owner remains claimed and cleanup must be retried. J2 relies on that source contract and makes no stronger hardware/SMP claim.
