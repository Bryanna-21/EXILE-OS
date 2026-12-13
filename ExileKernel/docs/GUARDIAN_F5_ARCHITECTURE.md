# GUARDIAN Phase F5 — Controlled Kernel Integration

## Scope

F5 introduces the controlled mediation gateway between GUARDIAN's central Phase B policy engine and the Phase F control plane. The gateway exposes one typed request boundary for kernel operations, device access, process operations, service operations, IPC transfers, network ingress, and network egress.

The kernel declares GUARDIAN A1/A2 and B–F modules only under the explicit `euk_guardian_f5` configuration. No F5 initialization or authorization call is added to the default boot sequence.

## Enforcement contract

1. The B policy engine must already be active. Its existing activation requires a verified A1/A2 boot grant.
2. The F5 coordinator must be explicitly activated after the policy engine.
3. Every request must match its typed enforcement point and subsystem.
4. Subject, resource, and operation identifiers must exactly match the B `AccessContext`.
5. B policy authorization is authoritative; F5 does not create a second allow-list.
6. The bounded monitor and audit log must both accept the event before the protected closure runs.
7. Any inactive state, invalid request, policy denial, or evidence-capacity failure blocks the protected closure.
8. Administrative lockdown is applied to the F control plane and then tightens the B engine.
9. Recovery remains restricted to F's explicitly authorized recovery operations. It restores only the control plane; it does not unlock the B policy engine. Protected operations remain denied until a fresh verified activation.

## Integration API

`IntegrationCoordinator::mediate` is the required call-site wrapper. The caller supplies a `SecurityRequest`, the matching B `AccessContext`, a monotonic tick, and the protected operation closure. The closure is never called unless authorization and evidence recording both succeed.

The request type distinguishes all seven integration points. The domain/subsystem mapping and identity tuple are checked before the policy engine is consulted.

## Deliberate limits

This phase supplies the compiled, opt-in integration gateway and typed call-site contract. It does not claim that the current scheduler, loader, driver registry, IPC transport, or network stack has already been rewritten to invoke the gateway. Those production call sites must adopt `mediate` as their implementations become available and must receive their own integration tests. It does not add a boot-path call, hardware DMA remapping, persistent storage, or cryptographic log attestation.

## Compatibility

- Rust `no_std`; fixed-capacity event and log storage.
- No unsafe code in the F5 subsystem.
- No new external crates or Serenity dependency.
- No changes to `Kernel/`, frame ownership, page-table ownership, or default boot behavior.
