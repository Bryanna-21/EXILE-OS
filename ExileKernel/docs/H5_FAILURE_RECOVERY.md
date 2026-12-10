# H5 failure and recovery

- Invalid configuration: constructor rejects it before creating coordinator state.
- Future/stale sample: rejected before planning or reclamation.
- Duplicate sample: coalesced and counted; it cannot repeat the prior batch.
- Sequence/clock regression: rejected.
- H3 planning error: propagated as an H5 error; no candidate is reclaimed.
- H3 reclamation error: batch stops immediately; H3 remains authoritative for transaction rollback and recovery.
- Repeated failures: coordinator pauses until a bounded backoff deadline; restart is explicit.
- H3 audit failure: coordinator enters Faulted and reports `AuditFailure`.
- Shutdown while Running: rejected; caller must not race shutdown with a tick.
- Restart: re-arms only a Stopped or Faulted coordinator and resets rate limiting/failure streak. It does not reconstruct or release H2 handles.

H5 telemetry records H3 lease pages relinquished, not physical pages guaranteed to have become free. H2 references and pins may legitimately keep physical memory allocated.
