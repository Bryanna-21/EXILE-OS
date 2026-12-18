# GUARDIAN Phase C Threat Model

Controls: explicit per-domain registration, resource-class binding, exact request-epoch binding, Phase B default-deny decisions, non-Copy permits, exact-context consumption, policy-generation freshness, and execution only after successful permit consumption. Registry lockdown rejects further registration.

Residual risks: no complete mediation until all privileged kernel/device/process/service call sites use `mediate`; no concurrency or interrupt synchronization; no persistent authorization receipts; no recovery protocol for registry lock; caller-supplied context authenticity is not established by this overlay. This phase does not claim system-wide zero-trust enforcement.
