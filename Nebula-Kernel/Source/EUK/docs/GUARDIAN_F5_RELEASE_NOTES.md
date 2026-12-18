# GUARDIAN Phase F5 — Release Notes

F5 adds an opt-in, bounded mediation gateway connecting the Phase B authorization engine with the Phase F administrative control plane and evidence pipeline.

The gateway recognizes kernel, device, process, service, IPC, inbound-network, and outbound-network enforcement points. It validates request identity against the policy context, denies by default through the existing B engine, records bounded evidence before running a protected operation, and propagates emergency lockdown to the central engine.

Activation is explicit and requires an already-active policy backend. Kernel module declarations are guarded by `euk_guardian_f5`; the default boot path remains unchanged.

F5 is an integration framework, not proof that every production subsystem call site is already connected. Scheduler, loader, driver, IPC, and network call-site adoption remains separately verifiable work.
