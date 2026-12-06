# EUK H3 — Physical Memory Reclamation and Lifecycle

## Verified repository baseline

- Repository: `Bryanna-21/EXILE-OS`
- Branch: `main`
- Commit: `006f43dde59ced0eab7100b1569ca717884bb486`
- H1 allocator: `ExileKernel/src/frame_alloc.rs`
- H2 owner: `ExileKernel/src/h2/ownership.rs`
- F4/E3 integration: current main tree at the baseline commit

The archive is an overlay for that exact main commit. It does not contain replacement
copies of H1, H2, `Kernel/`, or unrelated repository files.

## Dependency map

`H1 FrameAllocator -> H2 H2Memory -> H3 Reclaimer -> callers`

H1 remains the only physical-frame allocator. H2 remains the authority for frame
ownership, leases and pins. H3 stores one H2 lease in a bounded registry and never
frees a physical frame directly.

**Important ownership distinction:** successful H3 reclamation relinquishes H3's H2
lease. H2 may keep the physical frames allocated while another valid H2 lease or pin
exists. Consequently H3 reports `pages_relinquished`, not pages physically returned to
H1. This is deliberate: H3 cannot infer that a frame is free merely because its own
lease was released.

H3 logical references are separate from H2 leases. H3 pins are backed by real H2
`PinGuard` tokens retained in a bounded table. Callers must not create out-of-band H2
pins for an allocation after transferring its handle to H3; all H3-managed pins must
be released through the corresponding `H3Pin`.

## Lifecycle and transaction semantics

A request is checked against ownership, pin/reference counts, reservation overlap,
reclaimability and the conservative policy before entering the queue. The conservative
policy rejects `Critical` allocations and orders lower-importance allocations before
higher-importance allocations.

Execution transitions Registered/Eligible -> Planned -> Reclaiming -> Reclaimed.
If H2 release fails, the original H2 handle remains in the registry, the record becomes
RollbackPending, and the error is retained. Recovery revalidates the H2 handle before
returning the record to Eligible.

Transaction identifiers and accounting overflow are checked before irreversible H2
release. Multi-item work is intentionally expressed as independent transactions. A
failure in one item does not claim that previously relinquished leases were rolled back.

## Integration safety

`apply_h3.py` is an idempotent, exact-anchor, transactional patcher. It:
- adds `#[allow(dead_code)] mod h3;` beside the existing H2 declaration in `kernel.rs`;
- adds H2 to the focused and combined F4/Mission-F host harness crate roots, fixing the
  existing missing-`crate::h2` dependency used by `e3/vm/h2_provider.rs`;
- adds H3 audit, patcher and host/no_std validation to the existing GitHub Actions workflow;
- enables that workflow for `main` and the named H3 delivery branch.

It does not call H3 from the boot path, activate reclamation, switch CR3, or modify H1/H2.
If an expected integration anchor is absent or duplicated, the patcher refuses to write.
The `Reclaimer` is not yet instantiated by a production D5/E3 teardown callback, and
there is no automatic pressure-triggered reclamation worker. Those call sites remain a
separate integration milestone; this overlay supplies the bounded H3 manager and its
validated host/no_std test path without pretending that production callers already exist.

## Validation status

Verified in the packaging environment:
- ZIP integrity and SHA-256 inventory;
- Python syntax for all H3 scripts;
- H3 static architecture audit;
- integration patcher regression test, including idempotence and dormant boot checks.

Not verified in this environment:
- Rust host tests;
- warnings-denied `no_std` compile;
- pinned Rust 1.91.1 target build;
- default or U2 high-half kernel builds;
- QEMU;
- GitHub Actions execution.

A Rust toolchain is not available in the packaging environment. The added GitHub Actions
step runs the H3 host tests and `no_std` check after the overlay is applied.
