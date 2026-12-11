# J1 Failure and Recovery

Allocation reserves a registry slot before acquiring vectors. Each successful G3 lease
is recorded immediately. If a later allocation fails, J1 rolls back the partial set.
If rollback fails, the record is retained as `RecoveryPending`; no lease obligation is
discarded.

Release requires the non-clonable handle, checks that the supplied `HolderId` label
matches the record, marks the record pending, and then releases leases. `HolderId`
is caller-supplied metadata rather than a principal-authentication mechanism; the
handle is the capability proof. Successful releases are removed from the record.
Failed releases remain for retry.
The slot is retired only after all leases have been returned.

Registry tags reject foreign handles. Slot generations reject stale handles. E2
DeviceId generations and I1's device table reject stale device identities.

The registry is bounded by `N` records and the G3 pool's `V` vectors. Each request
is limited to 32 vectors. No heap allocation or background worker is used.
