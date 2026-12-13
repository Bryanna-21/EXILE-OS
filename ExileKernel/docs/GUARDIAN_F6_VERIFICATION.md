# GUARDIAN F6 — Verification Record

## Automated acceptance

The \`GUARDIAN Phase F6 Security Validation\` workflow runs:

- \`audit_guardian_f6.py\` for scope, F5 dependency, no_std source, and boot-boundary checks.
- \`test_guardian_f6.py\`, which executes the existing A1, A2, B, C, D, E, F, and F5 runners in order.
- Python bytecode compilation for the scripts.
- \`git diff --check\`.

Each existing phase runner performs its own Rust no_std compile and host-test execution. F5 additionally compiles the combined A1/A2 and B-F dependency graph with the F5 gateway.

## Evidence classification

| Evidence | Produced by this workflow |
|---|---|
| Static source audit | Yes |
| Rust no_std compile | Yes, per phase runner |
| Host unit tests | Yes, per phase runner |
| Cross-phase F5 harness | Yes |
| Adversarial QEMU runtime | No |
| Physical-hardware validation | No |
| DMA/IOMMU hardware enforcement | No |
| Live network ingress/egress integration | No |
| Complete production call-site mediation | No |

## Acceptance rule

F6 is ready for review only when every required workflow check is green. A failed or skipped phase runner is a failed validation result. No test result is inferred from module compilation alone.

## Known limitations

- The current tests are host tests and compile checks; they do not establish physical hardware behaviour.
- Existing process, service, IPC, device, and network engines are authorization/validation layers until actual production call sites adopt their mediation contracts.
- DMA isolation requires a separately implemented and tested platform backend.
- F5's gateway must be adopted by each real protected call site before complete mediation can be claimed.
