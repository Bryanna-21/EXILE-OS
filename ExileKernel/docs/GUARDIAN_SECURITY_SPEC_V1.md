# GUARDIAN Security Specification — Version 1.0 (Implementation Baseline)

## Security contract
GUARDIAN uses explicit authorization, least privilege, default-deny policy, bounded critical-path storage, validated state transitions and deliberate failure handling. A module is not considered operational until its enforcement point is connected and independently tested.

## Implemented layers
- A: boot-trust and early-security interfaces from the existing GUARDIAN A work.
- B: central policy engine and authorization modes.
- C: kernel, memory and device guard interfaces.
- D: standalone process, service, execution and IPC authorization interfaces.
- E: standalone packet parsing, firewall policy, flow tracking, rate limiting and network threat events.
- F: bounded threat monitoring, advisory response, structured logging, authenticated control-plane operations, policy update contracts and recovery interfaces.

## Integration status
D, E and F components remain opt-in interface layers until scheduler, executable loader, service manager, IPC transport, network stack, device paths, memory manager and kernel control call sites invoke them. No default boot-path change is included in this baseline.

## Evidence classes
Static audits, host unit tests, QEMU tests, physical-hardware tests and actual integration tests are distinct. Evidence for one class must not be represented as proof of another.

## Known non-goals
No claim of complete system-wide mediation, tamper-proof logs, cryptographic attestation, full TCP/IP stack, DMA isolation, verified boot hardware enforcement or physical-hardware validation is made by this specification.
