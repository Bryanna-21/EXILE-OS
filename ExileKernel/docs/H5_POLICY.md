# H5 pressure response policy

## Pressure classification

H5 consumes `H3Statistics.pressure`; H3 remains responsible for deriving pressure from H2/H1 statistics using `H3Config`'s existing 25/12/5 percent defaults (unless configured otherwise). H5 adds no free-page thresholds and does not silently change H3 configuration.

## Hysteresis

Pressure escalation takes effect on the first fresh sample. Recovery requires `recovery_samples` consecutive samples of the same lower pressure class. A changed lower class restarts the recovery count. The default of three is a configurable H5 policy choice, not an H3 requirement.

## Work budget

The default maximum successful reclamation attempts per step is Normal=0, Elevated=1, High=2, Critical=4. The maximum accepted budget per state is 32. Normal never triggers reclamation. These are H5 starter defaults, configurable by the integration owner; they are not claims about prior project requirements.

## Cooldown and stale samples

A distinct sample can trigger at most one work batch. The default cooldown is 100 caller-supplied ticks. Samples older than the configured maximum age (default 50 ticks), future samples, duplicate sequences, and regressing clocks are rejected or coalesced.

## Failure backoff

H5 stops a batch at the first H3 error. After the configured consecutive-failure limit (default three), H5 pauses until the configured backoff deadline (default 250 ticks). The coordinator does not retry an H3 transaction itself; H3 owns rollback and recovery.
