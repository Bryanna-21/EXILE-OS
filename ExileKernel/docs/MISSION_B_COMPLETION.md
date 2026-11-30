# Mission B completion — status: INCOMPLETE

Base reviewed for this integration: `main` at
`c12233da41b664de0ac1b0e712e55007460deb8d` (2026-11-30).
Proposed branch: `euk/mission-b-completion`.

This record distinguishes changes included in this integration from work that remains
unimplemented. It makes no QEMU, boot, or hardware-validation claim.

## Integration decisions

| Item | Decision |
|---|---|
| `src/frame_alloc.rs` | The supplied archive version is stale. Current `main` already has the stronger allocator implementation and `GenerationExhausted` handling. Preserve current `main`; do not replace it. |
| `src/heap.rs` | The supplied archive version is stale. Current `main` already has the newer heap implementation and `GenerationExhausted` handling. Preserve current `main`; do not replace it. |
| `src/kernel.rs` | The supplied archive version predates newer kernel and heap-backing integration. Current `main` already has the correctly ordered module declarations. Preserve current `main`; do not replace it. |
| `src/e3/vm/direct_map.rs` | Added: bounded backend over an explicitly validated, aligned physical/virtual window. |
| `src/e3/vm/mod.rs` | Registers `direct_map` in the E3 VM module. |
| `src/b3/scheduler_bridge.rs` | Corrects host test hooks to `extern "sysv64"`, matching the scheduler switch-hook ABI. |
| `scripts/test_b.py` | Adds a B1/B2 host test runner with a large test-thread stack and Windows-safe Rust source paths. |

## Outstanding work

- `DirectMapBackend` is not wired into the boot path.
- No CR3 activation, kernel-mapping preservation, TLB policy integration, or boot-time paging enablement is added.
- `heap.rs` remains an explicit-use heap; this integration does not make it a global allocator or add allocator locking.
- `phys_handoff.rs` is not connected to a production `FrameSink`/frame allocator handoff.
- Init-order wiring (frame allocator -> handoff -> heap -> backend -> VM) remains outstanding.
- B3/D6 architecture reconciliation remains outstanding; B3 and D6 remain separate implementations.
- AArch64 permission semantics and W^X review remain outstanding.
- No QEMU, bare-metal, or hardware validation is claimed.

## Validation status

The submitted archive reports prior host test runs, but those results were produced against
its stated older base (`48721a58`) and are not treated as validation of this updated overlay.
In this packaging environment, `rustc` and `rustfmt` were unavailable, so the updated overlay
could not be compiled or test-executed here.

Run from the repository root after extracting this bundle:

    python3 ExileKernel/scripts/test_b.py
    python3 ExileKernel/scripts/test_b3.py
    python3 ExileKernel/scripts/test_b4.py
    rustfmt --edition 2024 --check --config skip_children=true ExileKernel/src/e3/vm/direct_map.rs
    rustfmt --edition 2024 --check --config skip_children=true ExileKernel/src/e3/vm/mod.rs
    rustfmt --edition 2024 --check --config skip_children=true ExileKernel/src/b3/scheduler_bridge.rs
    git diff --check

These are host-side checks. Passing them does not establish boot or hardware readiness.
