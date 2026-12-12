# K5 — EUK Release Readiness and Acceptance Gate

## Result and scope

K5 defines the release contract, recovery policy, release evidence matrix and machine-checked blockers. This delivery is a **release-readiness framework**, not release authorization. The manifest deliberately keeps `release_authorized` false.

K1 and K2 are merged. K3 and K4 were merged as integration/architecture validation foundations, not as completed privileged runtime milestones. K5 must not promote their status without the evidence below.

## Initialization dependency graph

The dependency order is a safety contract, not a list of modules that may all be started unconditionally:

1. Validate the boot handoff and supported image/architecture metadata.
2. Normalize firmware memory ranges; reject overflow, overlap and malformed regions.
3. Reserve the bootstrap prefix, kernel image, handoff objects and memory-map storage.
4. Initialize and self-check the early allocator.
5. Hand eligible frames to the persistent H1 frame allocator and verify its invariants.
6. Run the H2 ownership boot self-check; preserve H1 as the physical-frame inventory.
7. Acquire valid heap backing and initialize the kernel heap.
8. Admit K2 mapping/protection operations only after authoritative frame and page-table ownership is available.
9. Establish GDT/TSS/IDT and the selected interrupt-controller policy before enabling the corresponding interrupt path.
10. Start the timer-driven scheduler only after trap entry, interrupt completion and context-switch ownership are valid.
11. Admit K3 process/address-space activation only after K2 memory, trap and scheduler acceptance.
12. Admit K4 SMP only after K3 process lifecycle acceptance; admit user-space driver isolation only after K3 ABI/capability acceptance.
13. Start optional device/service environments only after resource ownership, failure containment and restart policy are available.

The default boot tail remains conservative. A module being present, compiled or host-tested does not authorize its runtime activation.

## Teardown dependency graph

Teardown follows reverse ownership, with explicit quiescence barriers:

1. Stop admitting new work to the component being removed.
2. Revoke new device, IRQ, IPC and capability acquisitions.
3. Quiesce service/device activity and wait for in-flight operations to finish.
4. Stop or migrate affected threads; do not reclaim a running thread's stack.
5. Stop timer/interrupt sources only after their consumers are detached and completion/EOI ownership is settled.
6. Complete remote CPU acknowledgements and TLB shootdowns before reclaiming mappings or page-table frames.
7. Deactivate address spaces before releasing their page tables and backing frames.
8. Release IPC transfers, capabilities, process resources and owned device resources in reverse acquisition order.
9. Return physical frames only after all mappings, pins, leases and remote references are gone.
10. Verify allocator, ownership and resource invariants after teardown.

A timeout, missing acknowledgement, stale generation, uncertain ownership or failed scrub must fail closed: quarantine the resource or keep it allocated. Never convert uncertainty into a free operation.

## Failure recovery and panic policy

- **Before a trusted memory allocator exists:** use only bounded bootstrap/serial facilities; do not allocate to report an allocation failure.
- **Malformed boot handoff or memory map:** reject the handoff and halt. Do not guess defaults or continue with partially validated ranges.
- **Allocator or ownership invariant failure:** stop the affected path, preserve/quarantine uncertain frames and report a bounded diagnostic.
- **Page-table/map failure:** roll back only resources whose ownership is proven; retain or quarantine uncertain tables/frames. Never publish a partially installed mapping.
- **Trap/interrupt setup failure:** do not enable interrupts or schedule. A missing safe exception path is a boot blocker.
- **Scheduler/context-switch failure:** do not reclaim the outgoing stack until the switch-completion condition is proven. Avoid scheduling from an unsafe interrupt nesting state.
- **AP startup or remote acknowledgement failure:** keep the AP offline; do not treat an unacknowledged TLB shootdown as complete.
- **Driver/device failure:** revoke the affected resource lease, quiesce the device, preserve DMA safety and restart only through an independently validated supervisor. Without IOMMU enforcement, use an explicit trusted-DMA exclusion; do not claim isolation.
- **Kernel panic:** best-effort bounded serial diagnostics, no heap allocation, no blocking locks, no scheduler or device teardown from an unknown context, then halt. Automatic reboot is not assumed safe and is not part of this policy.
- **Recovery after reset:** restart from a separately authenticated boot image and trusted monotonic version state. Neither is implemented by this K5 framework.

## Signed boot, update and anti-rollback requirements

The current BootInfo parser checks structure, bounds, versions and consistency. Those checks are not a signature and do not authenticate the loader, kernel image, update manifest or firmware-provided metadata.

Release remains blocked until a future implementation supplies all of the following:

1. A documented root-of-trust and key enrollment/revocation policy.
2. Cryptographic verification of the bootloader, kernel image and signed update manifest before execution or installation.
3. Algorithm agility rules that reject unknown, deprecated and downgraded signature algorithms.
4. Signed version/build identity bound to the exact artifact digest and target architecture.
5. A monotonic anti-rollback value stored in a platform-protected location; a version field supplied only by the image is insufficient.
6. Atomic update staging, verification, commit and power-loss recovery.
7. A recovery image/key policy that cannot silently bypass signature or rollback checks.
8. Negative tests for invalid signatures, wrong keys, modified images, stale versions, replayed manifests and interrupted updates.

No signature verification, secure-boot enforcement, protected monotonic counter or anti-rollback implementation is introduced or claimed in this branch.

## Reproducible release artifacts

The current build tooling pins Rust 1.91.1 and defaults to the `x86_64-unknown-none` target. Explicit unpinned compiler or host-target overrides are diagnostic conveniences and are not release evidence.

A release candidate must:

- Build from a recorded immutable commit with a clean source tree.
- Use the pinned compiler, target, linker and declared build tools.
- Record compiler/tool versions, target, build flags, source commit and artifact SHA-256.
- Build twice in independent clean workspaces and compare normalized artifact hashes; any non-determinism must be explained and bounded.
- Preserve separate outputs for Multiboot and UEFI where each is supported; do not infer one from the other.
- Include symbol/map information and validation logs as provenance, not as substitutes for boot evidence.
- Keep generated artifacts outside the source tree and publish them only after all acceptance gates pass.

This framework does not claim that two independent release builds have already matched.

## Required acceptance matrix

| Area | Required evidence | Current K5 disposition |
| --- | --- | --- |
| K1 integration inventory | Static inventory and protected-boundary audit | Merged |
| K2 memory/traps/scheduler | no_std, host, default boot and fault-injection evidence | Merged; verify current CI |
| K3 process lifecycle | Real ring-3 QEMU process, CR3 isolation, fault exit and full reclamation | Blocked |
| K3 syscall/ABI/IPC | User-origin syscalls, authority-negative tests, IPC lifecycle | Blocked |
| K4 SMP | 1/2/4-vCPU lifecycle, remote TLB shootdown and stress | Blocked |
| K4 device boundaries | Admission, MMIO/IRQ/DMA teardown and fault containment | Blocked |
| Boot authenticity | Signature verification, key lifecycle and tamper-negative tests | Not implemented |
| Anti-rollback | Protected monotonic state and replay/downgrade tests | Not implemented |
| Reproducibility | Two independent builds with matching normalized hashes | Not proven |
| Release regression | All required CI and QEMU fault/SMP matrices green | Pending |
| Security/hardware | Reviewed threat model and recorded physical-hardware acceptance | Pending |

Host tests, static audits, compilation, QEMU and physical-hardware testing are distinct evidence classes. A green K5 framework workflow means its policy and blocker accounting are internally consistent; it does not mean the kernel is releasable.

## Exit rule

K5 may be marked release-ready only when every K3/K4 prerequisite is runtime-accepted, all signature and anti-rollback requirements are implemented and negatively tested, independent builds are reproducible, all required CI/QEMU suites pass, and security plus hardware acceptance are recorded. Until then, keep `release_authorized=false`.
