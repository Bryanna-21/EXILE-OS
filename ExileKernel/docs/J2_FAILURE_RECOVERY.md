# J2 failure and recovery

A successful `IrqTable::register` sets the corresponding outstanding bit. If a later registration fails, J2 calls `deregister` in reverse vector order. `Ok` clears a bit. An already-absent owner is treated idempotently as completed; a different owner is never removed and remains a recovery error. `Busy` retains it: the IRQ table has unpublished the handler but retains ownership while its in-flight counter has not drained. J2 preserves the rollback failure in `last_error(handle)` and the initiating registration failure in `primary_error(handle)`. The cookie and J1 lease must remain valid.

`unregister` and `recover` retry all remaining bits. The J1 handler-binding obligation is cleared only when every bit is gone. If the final J1 obligation clear fails, the J2 record is retained with zero vector bits so recovery can retry the J1 step. Do not release the J1 lease while J2 reports Bound or RecoveryRequired.
