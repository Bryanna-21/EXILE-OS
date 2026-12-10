# H5 testing and acceptance

The host harness compiles the actual H1 `frame_alloc.rs`, H2, H3, and H5 Rust source modules together. It runs their embedded Rust unit tests with warnings denied. The no_std harness compiles the same H1/H2/H3/H5 dependency closure for `x86_64-unknown-none` with warnings denied.

Coverage includes immediate escalation, hysteretic recovery, invalid configuration, duplicate/stale samples, H3 plan/reclaim integration, bounded work, cooldown, worker lifecycle, shutdown and restart. Existing H1/H2/H3/H4 audit and test scripts remain part of CI.

The workflow also builds both the default image and the opt-in `--h5` image. A successful compile is not a boot result. QEMU, SMP and physical hardware validation are reported separately and are not implied by these host/no_std checks.
