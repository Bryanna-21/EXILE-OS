# GUARDIAN F6 — Security Validation Architecture

## Purpose

F6 is the validation and evidence gate for the GUARDIAN A1-F5 implementation. It adds no runtime security engine and does not claim that a compiled interface is an enforced production call site.

## Validation layers

1. **Source-scope audit** — checks the exact F5/F6 change surface, required F5 dependency files, Rust source boundaries, and the opt-in F5 kernel declaration.
2. **no_std compilation** — each phase's existing runner compiles its production module surface with warnings denied.
3. **Host regression tests** — each phase's existing runner executes its own unit-test namespace.
4. **Cross-phase integration regression** — the F5 harness compiles A1/A2 and B-F together with the F5 mediation gateway, then executes F5 mediation, denial, identity-binding, lockdown, and recovery tests.
5. **CI integrity checks** — Python syntax and Git whitespace checks must pass; no validation step is permitted to fail silently.

## Required coverage and interpretation

| Roadmap area | Validation source | Evidence boundary |
|---|---|---|
| Boot trust and handoff | A1/A2 tests | Host and compile evidence; not firmware or Secure Boot attestation |
| Policy and zero trust | B tests | Software policy-engine evidence |
| Kernel/device domain guards | C tests | Authorization contracts; not live DMA/IOMMU enforcement |
| Process, service and IPC | D tests | Metadata, capability and IPC contract evidence; not full scheduler/transport mediation |
| Packet and firewall handling | E tests | Host parser, bounded table and policy tests; not a live NIC/network-stack test |
| Threat response and control plane | F tests | Host state-machine and bounded-evidence tests |
| Controlled mediation | F5 tests | Gateway contract tests; production call sites must still explicitly invoke \`IntegrationCoordinator::mediate\` |

## Fail-closed acceptance

The workflow fails if a required runner is missing, a no_std compile fails, a host test fails, the scope audit detects an unexpected path or forbidden source dependency, or Python/whitespace validation fails. No \`continue-on-error\` or success-masking shell fallback is allowed.

A successful F6 run establishes only the evidence classes actually produced by these commands. It does not convert host tests into QEMU or hardware evidence and does not prove complete system-wide mediation.

## Boot and ownership boundary

F6 does not edit \`Kernel/\`, does not add a module to the default boot path, does not invoke F5 from \`kernel.rs\`, and does not change frame ownership, allocator, address-space, DMA, or device contracts. F5 remains explicitly cfg-gated.
