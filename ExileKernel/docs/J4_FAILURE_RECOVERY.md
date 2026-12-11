# J4 Failure and Recovery

All validation and capacity checks occur before a route reservation is published. If either route or transaction capacity is exhausted, no record is inserted. A transaction owns exactly one reserved route slot; `commit` and `abort` each consume that transaction exactly once. A stale or foreign handle is rejected before mutation.

A caller may explicitly call `require_recovery` when an external future backend reports an ambiguous outcome. This moves the transaction and its reservation to `RecoveryRequired`; commit is then rejected, while explicit abort remains available. J4 itself performs no backend operation and never fabricates a successful recovery.

If a caller loses a transaction handle, the fabric's audit reports any orphan reservation as inconsistent; the current API intentionally does not silently reclaim it. Preserve the fabric and its ownership records for diagnosis rather than manufacturing a replacement handle. Hardware ambiguity does not arise in J4 because no hardware operation is performed. Future hardware backends must add explicit outcome/recovery contracts before they can change this rule.

Generation counters never wrap. A slot whose generation cannot advance is permanently retired. Counter overflow is checked before route publication or retirement.
