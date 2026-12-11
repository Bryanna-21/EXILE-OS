# J4 Architecture

J4 is a bounded, explicit, caller-driven **routing preparation** layer. It records controller descriptions, interrupt-source descriptions, validated route reservations, and committed software route metadata. It does not program or activate a controller.

## Ownership boundaries

- J1 remains the authority for device-bound interrupt leases and vector allocations. `j1_adapter` extracts lease identity only; it does not claim, release, or clone a lease.
- J2 remains the authority for handler binding lifecycle. `j2_adapter` validates a live binding against the existing registry and `IrqTable`; J4 never installs handlers.
- J3 remains the authority for delivery/completion coordination. `j3_adapter` extracts a generation-qualified delivery identity only; it does not dispatch, acknowledge, or complete.
- `irq::IrqTable` remains authoritative for handler execution. J4 does not call `irq::dispatch`.

## Registries and generations

The `InterruptFabric<C,S,R,T>` owns fixed arrays for controllers, sources, routes, and route transactions. Capacity is selected at construction and each dimension is capped at 256. Every slot has a non-wrapping generation. Exhausted generations retire their slot permanently. Handles are non-clonable and carry registry tag, slot, and generation.

Controller/source identities are unique within their respective registries. A controller or source cannot be retired while any reserved or active route references it. Controller, source, and route retirement all validate their recorded owner. A route is retired exactly once by its recorded owner.

## Routing transaction

1. `prepare_route` validates both handles, source/controller compatibility, capability masks, destination, policy, route uniqueness, and capacity. It then reserves one route slot and one transaction slot after all fallible checks.
2. `commit` revalidates source/controller generations and the exact reservation, then publishes the route as active and consumes the transaction handle.
3. `abort` removes the reservation and consumes the transaction handle.
4. Repeated commit/abort/retire attempts fail as stale or invalid-state operations.

No hardware side effect occurs during these phases. Therefore rollback is local and deterministic; `RecoveryRequired` is reserved in the state model for future backend ambiguity and is not reported as a successful hardware recovery.

## Diagnostics

Preparation failures increment checked failure accounting and append a structured reason to a fixed 16-record ring. The ring retains the most recent records and uses a checked monotonic sequence. Audit cross-checks registry generations, duplicate identities, route ownership, route-to-transaction reservations, capacity bounds, and transaction/retirement counters.

## Concurrency

All mutable fabric operations require caller-serialized exclusive `&mut` access. No lock, worker, timer, scheduler callback, global mutable registry, or SMP guarantee is introduced. This is not a claim that the entire interrupt-routing stack is SMP safe.
