# J2 API

- `BindingRegistry<N>::new(tag)`: fixed-capacity registry.
- `bind(j1, lease, &DeviceTable, &IrqTable, BindRequest)`: claims the J1 handler obligation, snapshots its G3 vectors, validates I1 identity, and publishes each handler through `IrqTable::register`. If partial rollback itself fails, it returns a handle in `RecoveryRequired`; inspect `state`/`last_error` and retry `recover`.
- `state(handle)`, `last_error(handle)` and `primary_error(handle)`: read-only lifecycle state and any retained failure.
- `begin_unregister(handle, lease)`: enter the pending state without pretending the handler has already been removed.
- `complete_unregister(handle, j1, lease, irq)`: remove each handler through `IrqTable::deregister`; release J1's binding obligation only after all vectors are released.
- `unregister(...)`: convenience wrapper for begin plus complete.
- `recover(handle, j1, lease, irq)`: retry pending IRQ cleanup.
- `audit(irq)`: bounded metadata/IRQ-owner consistency audit, including missing owners for tracked vectors and orphaned owners on vectors whose cleanup bit is clear.

`BindingHandle` is non-clonable and generation-qualified. J2 also records the J1 registry tag, lease generation, device identity, holder and complete G3 vector-lease generations, so a same-slot handle from another J1 registry is rejected. The handler cookie is caller-owned; it must remain valid until unregistration returns `Ok`. Pass the same `IrqTable` instance used by the dispatch path. `HolderId` remains a caller-supplied label, not authentication.
