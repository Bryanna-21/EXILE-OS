# H5 API

- `H5Config::conservative()` supplies configurable coordinator limits; it does not change H3 thresholds.
- `PressureSample::from_h3(stats, sampled_at, sequence)` carries H3's existing pressure classification.
- `H5Coordinator::new(config)` validates all bounded limits.
- `start()` explicitly enables calls to `tick`.
- `tick(&mut Reclaimer, sample, now)` performs one bounded synchronous step.
- `telemetry()` returns H5 coordination counters.
- `audit(&Reclaimer)` checks H5 counter invariants and delegates memory invariants to H3.
- `shutdown()` stops H5 coordination but does not reclaim or release any H2 ownership.
- `restart()` explicitly re-arms a stopped/faulted coordinator.

H5 does not expose a raw-address API, create H2 handles, call H1 directly, or construct an H3 reclaimer. The caller owns and supplies the actual `Reclaimer`.
