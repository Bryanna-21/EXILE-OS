
# J3 API

- `DeliveryPolicy::new(max_timeout_ticks, max_in_flight)` creates explicit bounded policy.
- `DeliveryCoordinator<N,Q>::new(tag, policy)` creates a fixed-capacity coordinator; `N` must be nonzero and both capacities must fit the 16-bit slot representation.
- `admit(j2, binding, irq, request, now)` requires a live J2 `Bound` binding, a clean J2/IRQ audit and a vector inside that binding's J1/G3 lease.
- `begin_irq_delivery(handle, j2, binding, irq, now)` marks the delivery as committed to the authoritative IRQ path. The caller must invoke that path immediately afterward; cancellation and replay are then forbidden.
- `record_irq_outcome(handle, j2, binding, irq, irq_outcome, now)` records the outcome returned by the authoritative IRQ path after the handler has run in interrupt context. J3 never invokes the handler.
- `acknowledge(handle, owner, now)` retires one synchronous completion exactly once.
- `defer(handle, owner, now, deadline)` reserves a bounded queue entry and returns a non-clonable `CompletionToken`.
- `complete(token, now)` removes the exact queue entry and retires the delivery exactly once.
- `cancel(handle, owner, now)` is limited to pre-dispatch records and deferred records with a known outcome. A dispatch-started record with an unknown outcome cannot be cancelled or replayed.
- `expire(now)` marks expired records `RecoveryRequired` without releasing their in-flight or queue ownership.
- `recover_delivery` and `recover_completion` restore a retained record only after a new valid deadline is supplied.
- `state`, `outcome`, `statistics`, `audit`, `in_flight`, `live` and `queue_len` are bounded read-only inspection APIs.

The `CompletionOwner` value is a caller-supplied label. It is not an authentication principal. `DeliveryHandle` and `CompletionToken` possession and generation validation are the capability boundary.
