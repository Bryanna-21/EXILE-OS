# EUK H5 architecture

## Contract reconstructed for implementation

H5 is a bounded coordinator over H3, not an allocator, ownership manager, or reclaimer. It consumes a timestamped copy of `Reclaimer::statistics().pressure`, applies coordination policy, asks the existing H3 planner for eligible candidates, and invokes `Reclaimer::reclaim` for a bounded number of candidates.

H1 remains the sole physical-frame inventory. H2 remains the sole lease/ownership authority. H3 remains the sole eligibility engine and reclamation transaction owner. H4 remains an explicit, separately gated E3 teardown path. D5 remains excluded.

## Data flow

1. The caller samples `Reclaimer::statistics()` and creates `PressureSample::from_h3(stats, tick, sequence)`.
2. The caller explicitly invokes `H5Coordinator::tick(&mut reclaimer, sample, now)`.
3. H5 rejects future, stale, duplicate, out-of-order, or clock-regressing samples.
4. Escalation is immediate; de-escalation requires repeated identical lower-pressure samples.
5. H5 applies cooldown and a configurable per-pressure work budget.
6. H5 obtains candidates from `Reclaimer::plan(&Reclaimer::policy())`.
7. H5 invokes `Reclaimer::reclaim` for no more than the configured budget, stops at the first error, and audits H3 afterward.

## Worker model

The repository's H1 allocator explicitly requires serialized mutable access and does not claim SMP-safe interior synchronization. The inspected kernel also has no established general-purpose memory-pressure worker contract. H5 therefore implements an explicitly driven state machine, not an OS thread, timer callback, interrupt handler, or background worker. It is not self-scheduling.

## Synchronization limitation

Rust's exclusive `&mut` references serialize each call to the coordinator and reclaimer. This does not make the subsystem an SMP worker or establish cross-CPU scheduling. The caller must provide serialized execution. No spinlock or lock-order contract is invented.
