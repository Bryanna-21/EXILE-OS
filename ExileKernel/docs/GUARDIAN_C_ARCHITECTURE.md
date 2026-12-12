# GUARDIAN Phase C — Domain Guard Interfaces

Phase C adds opt-in mediation interfaces for kernel-memory, device, process-data, and service resources. All decisions are delegated to the Phase B engine. A fixed-capacity registration bitmap keeps each domain disabled until explicitly registered. A Permit is non-Copy, binds the exact request context and policy generation, and is consumed before the supplied operation closure runs. The domain adapters are not wired into kernel call sites or the default boot path.

`mediate` is the supported enforcement boundary for callers that explicitly route an operation through it. Unrouted call sites remain outside Phase C coverage.
