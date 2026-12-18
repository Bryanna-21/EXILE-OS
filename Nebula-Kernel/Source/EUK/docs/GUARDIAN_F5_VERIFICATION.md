# GUARDIAN Phase F5 — Verification Record

The F5 workflow performs:

- A source-scope audit of the opt-in kernel declarations, seven typed enforcement points, and absence of F5 boot-path invocation.
- A `no_std` Rust compile of GUARDIAN A1/A2 and B–F plus F5 through a dedicated harness.
- Host tests for activation ordering, successful mediation, denial-before-operation, request identity/domain mismatch, emergency lockdown, and recovery restrictions.
- Python syntax validation and whitespace/error checks.

Evidence boundaries:

- The Rust harness is compile and host-unit-test evidence.
- The static audit is source-structure evidence.
- This workflow does not constitute QEMU, physical-hardware, DMA/IOMMU, or end-to-end network-stack evidence.
- Existing production call sites are not claimed to be mediated until they explicitly invoke `IntegrationCoordinator::mediate`.

Recovery validation also confirms that a successful control-plane recovery does not unlock the B policy engine or resume protected operations; a fresh verified activation is required.
