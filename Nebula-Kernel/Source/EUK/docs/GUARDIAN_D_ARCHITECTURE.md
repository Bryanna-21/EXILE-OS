# GUARDIAN Phase D — Process, Service and IPC Protection

Phase D is a standalone, opt-in no_std policy and enforcement layer. It adds incarnation-bound process identities, explicit capability sets, process lifecycle transitions, bounded process/service registries, checked resource accounting, executable authorization profiles, service identity validation, endpoint rights, IPC ownership/generation/length checks, explicit memory-sharing grants, and bounded behaviour counters.

The Phase C broker remains the policy enforcement authority. authorize_process and authorize_service consume Phase C permits bound to the exact request and current Phase B policy generation. Callers must construct a matching Phase C context and register the corresponding Process or Service domain before use.

No scheduler, executable loader, service manager, IPC transport, page-table manager, or kernel call site is modified by this overlay. It does not claim actual process isolation or complete mediation until those real operations are routed through these interfaces.