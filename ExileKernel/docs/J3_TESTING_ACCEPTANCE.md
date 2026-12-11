
# J3 testing and acceptance

`test_j3.py` compiles the actual J3, J2, J1 and IRQ production source modules in one host test harness with warnings denied, runs deterministic tests, then compiles the same source closure as `no_std` for `x86_64-unknown-none` with warnings denied.

Coverage includes live J2 binding admission, invalid vectors, duplicate identities, handler lifecycle races, explicit dispatch-start marker, test-only IRQ-table dispatch, outcome recording without handler invocation, unknown-outcome cancellation/replay rejection, and IRQ in-flight accounting, handled/unhandled results, wrong-owner and duplicate acknowledgement, deferred completion, queue exhaustion, cancellation, timeout, recovery, stale generations, capacity, clock regression, audit invariants and statistics.

`test_j3_integration.py` builds both the unchanged default kernel image and the explicit `--j3` image. The workflow also executes J2/J1/I1/G3 and H5/H4 predecessor regressions.

A successful host/no_std build is not a boot result. QEMU evidence and physical interrupt-controller/hardware evidence are separate. J3 does not implement or claim hardware interrupt delivery.
