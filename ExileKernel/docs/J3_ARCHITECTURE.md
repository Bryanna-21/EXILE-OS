
# J3 architecture — interrupt delivery and completion

J3 is a bounded, explicitly driven software-delivery coordinator. It sits above J2 and uses the existing J2 `BindingRegistry` and `BindingHandle` as the handler-lifecycle authority. It does not create another handler registry, vector allocator, IRQ table, timer, worker or scheduler.

## Data path

1. A caller submits a `DeliveryRequest` containing a vector, nonzero sequence, completion-owner label and absolute caller tick deadline.
2. `DeliveryCoordinator::admit` validates policy, checks the live J2 binding, confirms the vector is part of that binding's retained J1/G3 lease, and reserves one bounded J3 slot.
3. Immediately before the authoritative IRQ entry/dispatch path invokes the bound handler, the caller calls `begin_irq_delivery`. This marks the record as dispatch-started and forbids cancellation or automatic redispatch.
4. The authoritative IRQ entry/dispatch path invokes the handler in interrupt context, with interrupts disabled, and maintains its own per-vector in-flight accounting.
5. After that path returns, the caller reports the resulting `irq::Outcome` to `DeliveryCoordinator::record_irq_outcome`. J3 revalidates the same J2 binding and IRQ-table audit before recording the result.
6. J3 never calls `irq::dispatch`, invokes a handler pointer, synthesizes interrupt context, or substitutes a software controller. This prevents ordinary software callers from violating the handler's interrupt-context contract.
7. The delivery remains in-flight until direct acknowledgement, permitted deferred cancellation, or deferred completion. Deferred work is stored in a fixed-capacity queue and completed explicitly by its non-clonable `CompletionToken`.

J3 is a completion coordinator layered after authoritative IRQ dispatch. It does not implement physical interrupt-controller acknowledgement or software handler execution.

## State model

`Admitted -> Dispatching -> AwaitingAcknowledgement -> Completing -> Completed`

`AwaitingAcknowledgement -> Deferred -> Completing -> Completed`

`Admitted -> Cancelled` and `Deferred -> Cancelled` are permitted cancellation paths.

`Admitted`, `AwaitingAcknowledgement` or `Deferred` may enter `RecoveryRequired` on timeout. Recovery retains the record, in-flight count, and any deferred queue ownership. A caller must explicitly supply a new deadline and recover the same capability before continuing. A dispatch-started record without a known outcome cannot be cancelled or replayed; recovery may extend its reconciliation deadline but keeps it in `RecoveryRequired` until the actual IRQ outcome is recorded.

Created and Validated are transient validation phases, not published registry states. Failed is reserved for diagnostics; J3 does not silently retire a record into it.

## Ownership and generations

`DeliveryHandle` and `CompletionToken` are non-clonable. Registry tags and slot generations reject foreign or stale capabilities. A completion-owner number is only an accounting label, not authentication. The capability object is the software authority.

J3 retains the J2 registry tag and `BindingId` captured at admission. Dispatch checks both again, then requires J2 to report `Bound`, its IRQ audit to be clean, and the requested vector to remain in the J2 lease snapshot.

## Bounds and concurrency

All records and queue entries use fixed-size arrays. No heap allocation, global mutable state, background worker, timer callback, or lock is introduced. The coordinator is mutated through `&mut self`; callers must serialize coordinator operations. This does not establish SMP synchronization for J3. Actual handler execution and its interrupt-context contract remain exclusively owned by the existing IRQ entry/dispatch path and its atomic in-flight counter.

Deadlines use caller-supplied monotonic ticks. The caller is responsible for supplying a single monotonic time domain and invoking `expire` or recovery methods. J3 does not read a hardware clock or schedule expiry itself.
