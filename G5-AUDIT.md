# G5 repository audit

**Repository:** `Bryanna-21/EXILE-OS`  
**Audited revision:** `d8a0a587dadc6faec9ebc65480ab160c858e7442`  
**Integration base:** `main`  
**G4 status:** merged by PR #63; merge commit is the audited revision.  
**G5 branch at audit time:** absent; installer creates the dedicated local branch only when run from the exact base revision.

## Reusable implementation inventory

| Existing source | Reusable responsibility | G5 treatment |
|---|---|---|
| `ExileKernel/src/d5/usermode.rs` | Existing x86-64 syscall register convention; D5 calls 0–4; `UserMemory`; user-range policy; return-frame validation; syscall outcome and SYSRET/IRET selection; SYSCALL MSR programming and bare-metal entry code | Keep authoritative. G5 adapters call its memory and return validation APIs and preserve D5 syscall numbers. |
| `ExileKernel/src/d5/process.rs` | Process identity, process lifecycle, threads, address-space ownership, teardown and collection | Do not add a second process table. G5's policy table is keyed by a kernel-issued identity token and must be removed only after D5 teardown completes. |
| `ExileKernel/src/d5/address_space.rs` | Per-process page-table access, user mapping checks and user copy implementation | Reuse through D5 `UserMemory`; G5 does not walk page tables or copy through raw pointers. |
| `ExileKernel/src/b3/user_memory.rs` | B3 adapter that binds copies to a selected D5 process address space and checks permissions | Existing B3 IPC memory adapter remains authoritative for B3 calls. |
| `ExileKernel/src/b3/syscall_dispatch.rs` | Routes IPC syscalls `0x40..=0x48`, resolves trusted process owner, parks/resumes blocked calls, and delegates return validation to D5 | Keep as the B3 IPC route. G5 defines no second IPC syscall path. |
| `ExileKernel/src/b3/cap_space.rs`, `cap_rights.rs`, `ipc.rs`, `ipc_abi.rs`, `ipc_service.rs`, `process_lifecycle.rs` | Owner-bound capabilities, rights, bounded IPC, syscall ABI, service ownership, process/thread cleanup | Keep existing authorization and teardown. G5's routing contract delegates B3 IPC to these modules. |
| `ExileKernel/src/d6/capability.rs`, `object.rs`, `handle.rs`, `ipc*.rs`, `service.rs` | Newer object/capability/handle/IPC/service primitives with generation and ownership checks | G5 exposes adapters to D6 instead of creating another table. No claim is made that all D6 APIs are wired to the active syscall path. |
| `ExileKernel/src/syscall.rs` | Small architecture-neutral syscall registry | Not replaced. G5 adds a separately namespaced, default-deny extension registry for G5-owned calls only. |
| `ExileKernel/src/g4/*` | ELF64 validation, load planning, image construction and G4 process-image adapter | Reused by the G5 build dependency; no ELF loader is added. |
| `ExileKernel/src/gdt.rs`, `idt.rs`, `arch/x86_64/entry.S`, `arch/x86_64/exceptions.S` | Descriptor encoding, trap and boot assembly foundations | No duplicate GDT/IDT or ring-transition assembly is added. |
| `ExileKernel/scripts/build.py`, `scripts/test.py` | Existing opt-in build and host-test entry points | Installer adds `--g5` and invokes the focused G5 test/audit scripts. Default build behavior remains unchanged. |

## Missing or incomplete integration points

1. **Policy is not yet installed at the live common syscall call site.** The G5 package provides a per-process policy table, preflight routing, a policy-gated D5 adapter, and G5 extension dispatch. The kernel's runtime setup must supply the trusted process identity/policy and route each entry through these adapters before calling D5/B3. Merely compiling `mod g5` does not enforce the policy.
2. **The current D5 syscall numbering is already occupied.** D5 owns numbers `0..=4` (`exit`, `yield`, `sleep_ticks`, `getpid`, `write`). G5 retains those meanings and assigns extensions `5..=8`. B3 retains `0x40..=0x48`; reserved `0x10..=0x3f` remains unavailable.
3. **Per-CPU syscall state is not established.** D5 documents a single global `SYSCALL_CPU`; this is not a demonstrated per-CPU setup for SMP. G5 does not invent a second per-CPU state block.
4. **Privilege-transition prerequisites remain outside G5.** D5 documents that exception entry/exit needs correct `swapgs` handling and that TSS `RSP0` must track the same kernel stack used by syscall entry. The GDT/TSS module builds and validates descriptor data, but its own header says it does not execute `lgdt`, segment reload, or `ltr`.
5. **No complete runtime launch chain is demonstrated by source integration alone.** G4 provides process-image construction and preparation, but the ordinary boot path does not thereby prove that a user process is started and safely returned from.
6. **D6 and B3 are distinct existing layers.** B3/B4 contains the documented D5 syscall dispatch bridge for `0x40..=0x48`; D6 provides newer capability/handle/IPC primitives. G5 does not silently replace B3 with D6 or claim D6 is fully wired into the live entry path.

## Proposed G5 source files

See `G5-MANIFEST.txt` for the complete inventory. The 29 Rust files are all under `ExileKernel/src/g5/`. They implement ABI metadata, stable number allocation, safe decoding, per-process policy storage, trusted caller resolution, default-deny dispatch, D5 memory/return adapters, D6 capability/handle adapter contracts, IPC preflight, transfer preflight, service handlers, and bounded audit recording.

## Existing files requiring integration changes

- `ExileKernel/src/kernel.rs`: compile `g5` only under `cfg(euk_g5)`.
- `ExileKernel/scripts/build.py`: add `--g5`, imply existing D6/G4 compile dependencies, and pass `--cfg euk_g5`.
- `ExileKernel/scripts/test.py`: invoke G5 static audit and host/no_std test script.

No existing D5, B3, D6, G4, Serenity, or boot source is overwritten by this package. The installer refuses if a G5 path already exists or any expected integration anchor differs.

## Dependencies and ordering

1. D5 process table and address-space/user-memory facilities must be initialized.
2. Trusted process identity must be derived from the kernel process/thread tables, never supplied by user registers.
3. Install a deny-by-default policy for each process; allow only the calls that process is permitted to use; seal the policy before user execution.
4. Route D5 calls through the policy preflight, G5 extension calls through the G5 registry, and B3 IPC calls through the existing B3 dispatcher.
5. Capability and handle adapter implementations must resolve against the caller's own D6 table (or preserve B3's existing owner checks for B3 IPC).
6. On process exit, D5/B3/D6 teardown must finish before removing the associated G5 policy record.
7. Hardware execution remains gated on the existing D5 syscall MSR, GS, TSS, exception-entry, scheduler and user-launch prerequisites.

## Audit conclusion

The repository already contains substantial D5, B3/B4, D6 and G4 machinery. A second loader, address space, process table, capability table, IPC queue or ring-transition assembly would be duplicative and unsafe. G5 therefore adds policy and adapter layers only. This overlay is an engineering foundation and is **not** represented as a completed, end-to-end production isolation boundary until the runtime call site, per-CPU state, exception GS handling, TSS setup and controlled user-mode QEMU test are integrated and validated.
