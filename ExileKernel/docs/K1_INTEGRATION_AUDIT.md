# K1 — EUK Kernel Integration Audit

**Audit baseline:** `main` at `0b7860c9bae6364b48827b2a0a7a9e11446813c9`  
**Scope:** `ExileKernel/` only. This is an integration and evidence audit, not a kernel implementation milestone.  
**Protected boundary:** `Kernel/`, the current default boot route, and existing OS ABI are outside scope and must remain unchanged.

## Executive result

EUK is an original, standalone Rust `no_std` x86-64 kernel with minimal architecture assembly. Its intended long-term architecture is hybrid: privileged kernel mechanisms own memory, execution, isolation, capability enforcement and hardware control; filesystems, networking, package management and most device services are intended to live behind controlled service interfaces. That hybrid service split is an architectural direction, not a claim that a complete user-service environment already exists.

The repository has substantial implementations across memory ownership, virtual memory, traps, interrupt routing, scheduling, processes, capability/IPC, device resources and SMP. The integration gap is that these subsystems are not one continuously active booted execution system. The normal boot path deliberately remains conservative; many components are compiled but dormant, or run only under explicit build flags and dedicated test paths.

## Default boot path: what is actually active

Source inspected: `src/kernel.rs`, `src/boot_foundation.rs`, `src/early_alloc.rs`, `src/frame_alloc.rs`, `src/h2/lifecycle.rs`, `src/heap.rs`, `src/heap_backing.rs`.

The shared Multiboot/UEFI boot tail currently:
1. Validates the Multiboot handoff or UEFI BootInfo through its respective bounded parser/validator.
2. Normalizes memory ranges and reserves the bootstrap prefix, kernel image, handoff object and memory-map storage.
3. Initializes and self-checks the early allocator.
4. Hands remaining eligible pages to the persistent frame allocator and checks allocator invariants.
5. Runs the H2 boot ownership self-check.
6. Acquires identity-mapped heap backing, initializes the kernel heap, and exercises one bounded allocation/deallocation.
7. Runs only explicitly configured self-tests (PCI, VM, traps, IRQ, SMP, high-half).
8. Without an opt-in demo or high-half path, prints `EUK BOOT_OK` and halts.

This is a genuine kernel bootstrap and memory-ownership path. It is not yet a general-purpose interactive operating system: no normal user process is launched, no general driver/service environment is started, and the default path does not start the scheduler or enable a general interrupt-driven execution lifecycle.

## Subsystem inventory

The machine-readable source of truth for this audit is [K1_SUBSYSTEM_MATRIX.json](K1_SUBSYSTEM_MATRIX.json). It distinguishes:
- **default_integrated** — called by the ordinary boot path;
- **opt_in_runtime** — has an explicit runtime path, but not in ordinary boot;
- **compiled_dormant** — compiled or linked without ordinary runtime activation;
- **host_model_only** — current evidence is model/host testing, not privileged hardware execution;
- **partial** — meaningful implementation exists, but the end-to-end contract is incomplete;
- **unverified_hardware** — source and/or emulator evidence exists, but real-hardware validation is absent.

A module's presence, compilation or unit tests do not establish runtime integration. QEMU evidence is only credited where a dedicated boot test is present; it is not upgraded to real-hardware evidence.

### Memory and protection

- The early allocator, physical frame allocator, H2 ownership and H3 reclaim policy are distinct layers with different roles. The normal boot path initializes the early allocator, hands off frames, checks the persistent allocator and invokes the H2 boot self-check.
- H3, H4 and H5 provide reclamation, teardown and pressure coordination layers. Their existence does not mean all of those lifecycle paths are continuously driven by normal boot.
- E3 VM and E4/F4 address-space mechanisms exist; F4 is explicitly documented as compiled but not called from the normal boot path. U2 high-half activation, U3 guarded stacks and U4 high-half trap readiness are separately gated.
- The bootstrap identity map remains a major protection limitation. W^X and actually unmapped guard pages must be demonstrated in the live page tables before untrusted code is admitted.

### Exceptions, interrupts and timers

- IDT and trap construction/dispatch code exists. The privileged IDT load and exception path are gated and have separate emulator verification; the normal boot path does not enable interrupts.
- C3 includes PIC/PIT, ACPI/MADT, APIC/IOAPIC and HPET code. The default hardware-facing IRQ self-test uses the PIC/PIT fallback when the relevant MMIO windows are not mapped.
- J1–J5 add resource ownership, handler lifecycle, delivery/completion coordination, routing preparation and firmware topology discovery. J4 explicitly says it does not program hardware. J5 firmware facts are candidates, not proof of controller coverage, GSI reachability or working interrupt delivery.
- Timer tick accounting is not equivalent to a scheduler being preempted by a hardware timer.

### Threads, processes and privilege

- Scheduler policy, run queues, kernel stacks, context-switch assembly and SMP dispatch infrastructure exist. The D3 cooperative scheduler/context-switch demonstration is explicitly opt-in; normal boot does not start it.
- D5 contains process, ELF, TLS, synchronization, preemption and user-mode building blocks. Those modules are selected by feature configurations; a process table is not started by the ordinary boot tail.
- D6 and B3/B4 provide capability/IPC mechanisms and lifecycle/syscall bridges behind explicit build selection. The default boot path does not launch a ring-3 process that exercises this interface.
- The end-to-end chain still needs one owner-consistent process identity, address-space activation, safe user copy, syscall dispatch, blocking/resume, and teardown path proven by an actual user program.

### Devices, drivers and SMP

- PCI discovery and G2/G3 resource abstractions are feature-gated. Discovery is not the same as driver activation; current PCI self-test explicitly reports that drivers are not started and bus mastering is disabled.
- I1/J-series device and interrupt-resource abstractions establish ownership boundaries, but they do not constitute a complete device-driver ecosystem.
- SMP has CPU-local state, AP startup, local APIC, IPI, locks, FPU, timers and TLB shootdown modules. The kernel boot path is selected only with `--smp`; ordinary boot remains BSP-only. A source inventory cannot establish robust multicore correctness without repeatable SMP emulator stress and hardware validation.

## K1 blockers and their owners in K

| ID | Blocker | Required resolution | Planned milestone |
|---|---|---|---|
| K1-B01 | Multiple memory ownership layers are not one proven live VM lifecycle | Define authoritative frame/table ownership; connect map, protect, unmap, reclaim and rollback with leak/double-free tests | K2 |
| K1-B02 | Bootstrap mappings do not provide final W^X/guard guarantees | Install and verify live page permissions and genuinely unmapped guard pages | K2 |
| K1-B03 | Trap readiness, interrupt controller setup and routing evidence are fragmented | Establish safe ordered init, MMIO mappings, controller selection, EOI and fault-injection matrix | K2 |
| K1-B04 | Timer source and scheduler are not one ordinary runtime path | Connect timer ticks to IRQ-safe scheduling, context switching, blocking and wakeup | K2 |
| K1-B05 | Process and user-mode modules are not booted as one lifecycle | Launch and exit a real ring-3 test process with address-space and stack reclamation | K3 |
| K1-B06 | Syscall/capability/IPC code lacks a demonstrated live user caller | Validate process-owned authority, copyin/copyout, rights checks, transfer, blocking and teardown | K3 |
| K1-B07 | SMP modules are opt-in and require end-to-end proof | Validate AP lifecycle, per-CPU scheduling, lock/preemption rules, IPI and TLB shootdown under stress | K4 |
| K1-B08 | Device discovery is ahead of the safe driver lifecycle | Define driver admission, resource capabilities, interrupt/DMA policy and crash containment | K4 |
| K1-B09 | Secure boot/update and recovery are not a completed release policy | Define trust root, signature/update policy, anti-rollback, recovery and reproducible release evidence | K5 |
| K1-B10 | Verification evidence is split across many feature workflows | Maintain a release matrix that ties each claim to a reproducible test and target | K5 |

## Dependency order

`K1 audit → K2 memory/protection → K2 traps/interrupts/timer → K2 scheduler → K3 process/address-space lifecycle → K3 user mode/syscalls → K3 capabilities/IPC → K4 SMP/device boundaries → K5 recovery/release acceptance → dedicated debugging and hardening.`

This order is intentional. User mode must not be enabled before memory protection and fault containment are real. Timer preemption must not be enabled before trap entry, controller completion and IRQ-safe synchronization are proven. SMP must not be treated as complete before the single-CPU contracts are stable.

## Evidence and CI observations

- The source-level claims above are anchored to the exact paths in the subsystem matrix.
- Existing feature workflows remain the authority for their respective host, no_std, build and QEMU claims. K1 does not relabel host/model tests as hardware tests.
- During this audit, the `EUK F4, U2 and H3 Candidate Validation` run at the audited baseline was observed failing in the U2 host harness: `virt_addr.rs`'s crate-level `#![no_std]` attribute is rejected as an unused attribute when compiled as a child module with warnings denied. The H1/H2/H3 host and no_std stages passed in that run. This is recorded as a harness/compiler integration defect, not as proof of a U2 runtime defect. It is not silently fixed in K1.
- K1 adds a static audit workflow only. It does not attempt to repair or weaken other feature workflows.

## Scope and exit criteria

K1 is complete when:
1. The subsystem matrix and dependency register are committed.
2. Every matrix evidence path exists and the audit script validates the matrix.
3. The K1 GitHub Actions audit is green on the latest PR head.
4. `Kernel/`, `ExileKernel/src/kernel.rs` and the ordinary boot behavior are unchanged by K1.
5. The K1 pull request remains open for owner review and merge.

No kernel runtime code is changed by this milestone. K2 is intentionally delegated as a separate implementation mission after this audit is merged.
