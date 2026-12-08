# EUK U4 — Implementation Plan

## Baseline (verified before any edit)

| Item | Value |
|---|---|
| Remote | `Bryanna-21/EXILE-OS` (remote URL spells it `exile-os`), kernel directory `ExileKernel/` |
| Upstream main inspected | `b08e117f3d87be5bb3dbb26a4236ddc9144030ba` (merge of PR #70, H3 memory reclamation) |
| U4 baseline commit | `09bc964c134ad9615a3ea88cafdeec8bf4b5aad9` (pushed repair baseline: U3/U2/H3 integration plus H3 candidate imports; upstream reference `b08e117f3d87be5bb3dbb26a4236ddc9144030ba`) |
| Working tree at start | clean at pushed baseline `09bc964c134ad9615a3ea88cafdeec8bf4b5aad9` |
| Branch | `repair/euk-u3-h3-integration-2026-12-07` (existing, clean pre-U4 repair baseline) |
| Toolchain here | host rustc 1.97 (`EUK_ALLOW_UNPINNED_RUSTC=1`); pinned 1.91.1 is CI-only |

Protected, not modified by U4: `Kernel/` (Serenity), `ExileKernel/src/frame_alloc.rs` (H1), `src/h2/`, H3 production sources (the H3 host test receives only the missing `ReclaimPolicy` trait import),
`src/u2/`, `src/u3/`, boot assembly and linker scripts, `idt.rs`, `gdt.rs`, `exceptions.S`, `syscall.rs`, UEFI loader,
all earlier Python infrastructure. `audit_u4.py` enforces this against git.

## Evidence-derived scope

The roadmap items are taken from what the repository says is missing, not invented:

1. `scripts/build.py` rejects `--high-half` together with `--traps`/`--irq`. A high-half kernel therefore has **no IDT**:
   any fault is a triple fault.
2. `docs/U3_GUARDED_KERNEL_STACKS.md` states that without an IDT a guard-page hit is a triple fault and cannot be
   diagnosed; U3's overflow test had to read QEMU's `-d int` log.
3. `stacks::install_bsp(map_limit)` rejects any IST stack above an identity-map bound, which a high-half image can never
   satisfy, and `trap_selftest()` assumes the identity-mapped bootstrap tables.
4. U2 already provides everything required to *prove* mappings by virtual address (`table_walk::translate`, segment
   layout, direct map); U3 provides the stack geometry. Nothing ties them to the trap path.

**U4 = trap and fault readiness for the opt-in high-half kernel**: prove, against the live U2 tables, that the IDT, GDT,
TSS, IST stacks and every handler are mapped with the correct rights, then load the existing trap machinery, and turn
every fatal kernel fault into a named cause (null dereference, write to text, NX violation, stack overflow with slot, …).

Not in scope (and not invented): recoverable faults, user mode, demand paging, SMP/IRQ in the high half, IST guard pages,
a new frame allocator, any change to H1/H2/H3.

## Interfaces, dependencies, invariants

* Reused unchanged: `traps::init_bsp`, `traps::handle`, `idt`, `gdt`, `exceptions.S`, `u2::table_walk`, `u2::segments`,
  `u2::layout`, `u3::Geometry`, `u3::hw::DirectPhys`, `d5_address_space::PhysMem`.
* Added read-only accessors (no behaviour change): `stacks::bsp_layout()`, `traps::idt_layout()`.
* H1 remains the sole frame allocator, H2 the ownership overlay, H3 above H2: U4 allocates no frames and touches no
  tokens (`audit_u4.py` rejects such identifiers in U4 production code).
* Single CPU. Interrupts stay off. Every kernel-mode fault stays fatal; the C2 action decision is untouched.
* Opt-in: everything is behind `cfg(euk_u4)` / `build.py --high-half --u4`. Default, UEFI and plain `--high-half` images
  are byte-identical in `.text`/`.data` to the baseline (see report).

## Failure conditions handled

Preflight refuses (before any CPU state changes) on: kernel root not active, unaligned/empty/overlapping/outside-image
trap objects, any page of any object unmapped, user-accessible, read-only or executable, handler table wrong length /
null / outside text, handler page not executable or writable/user. Lifecycle misuse (`Idle→Checked→Loaded→Verified` out of
order) is `BadTransition`. Corrupt page-fault error codes are `BadErrorCode`. A stale CR2 never yields a false stack-overflow
claim (CR2 **and** RSP must both be in the same guard).

## File inventory (29 tracked payload files: 24 new + 5 modified, plus the generated repository manifest; see `u4_manifest.json`)

| # | Path | Kind | Purpose / functionality | Depends on | Validation |
|---|---|---|---|---|---|
| 1 | `src/u4/mod.rs` | new | module graph, cfg gating, scope documentation | all U4 modules | no_std compile, audit module-graph checks |
| 2 | `src/u4/error.rs` | new | `Error` taxonomy, `From<u2::Error>` | u2 | host tests |
| 3 | `src/u4/pf_error.rs` | new | decode `#PF` error code, reject undefined bits, access kind | — | host tests |
| 4 | `src/u4/region.rs` | new | classify any VA into image segment / boot stack+guard / U3 slot guard+body / direct map / null / user / non-canonical | u2::segments, u3::Geometry | host tests incl. cross-check vs real `kstack::StackPool` |
| 5 | `src/u4/cause.rs` | new | fault cause model and classifiers for `#PF` and `#DF` | region, pf_error | host tests |
| 6 | `src/u4/diagnosis.rs` | new | (vector, error, CR2, RIP, RSP) → `Diagnosis` | cause, region | host tests |
| 7 | `src/u4/report.rs` | new | stable one-line report format, `Sink` abstraction | diagnosis | host tests (exact string), QEMU |
| 8 | `src/u4/trap_memory.rs` | new | bounded, validated set of trap objects (IDT/GDT/TSS/IST) | u2::layout | host tests |
| 9 | `src/u4/live_check.rs` | new | prove every page of every object mapped supervisor/RW/NX in live tables | u2::table_walk | host tests on real page tables, QEMU |
| 10 | `src/u4/handler_check.rs` | new | validate the 256-entry handler table and handler page rights | u2::table_walk | host tests, QEMU |
| 11 | `src/u4/bringup.rs` | new | lifecycle state machine | error | host tests |
| 12 | `src/u4/runtime.rs` | new | hardware glue: preflight → `init_bsp` → post-check; trap-path diagnosis entry | traps, stacks, u2, u3 | no_std compile, QEMU |
| 13 | `src/u4/probes.rs` | new | deliberate-fault probes for boot tests (cfg per probe) | — | QEMU (six probes) |
| 14 | `src/u4/tests.rs` | new | 32 host tests | real U2/U3/kstack code | `test_u4.py` |
| 15 | `scripts/test_u4.py` | new | host test + no_std compile harness with count guard | rustc | self |
| 16 | `scripts/audit_u4.py` | new | static audit of protected paths, hygiene, opt-in, deliverables | git | self |
| 17 | `scripts/u4_qemu_test.py` | new | GRUB/QEMU boot tests incl. regressions and flag rejection | qemu, grub | self |
| 18 | `scripts/apply_u4.py` | new | transactional, idempotent, hash-verified patcher | manifest | patcher tests (report) |
| 19 | `scripts/make_u4_manifest.py` | new | manifest + SHA-256 generator/verifier | git | self |
| 20 | `docs/U4_HIGH_HALF_TRAPS.md` | new | design, sequence, limits | — | review |
| 21 | `docs/U4_IMPLEMENTATION_PLAN.md` | new | this document | — | review |
| 22 | `docs/U4_IMPLEMENTATION_REPORT.md` | new | measured results, limitations | — | review |
| 23 | `.github/workflows/euk-u4.yml` | new | dedicated CI (pinned 1.91.1) | — | **not executed here** |
| 24 | `src/kernel.rs`, `scripts/build.py`, `src/stacks.rs`, `src/traps.rs` | modified | integration (opt-in), accessors | — | builds, QEMU, audit |
| 25 | `src/h3/tests.rs` | modified | import `ReclaimPolicy` so the existing H3 host tests can call trait methods | H3 policy | `test_h3.py`; no production behavior change |

`u4_manifest.json` (machine-readable, SHA-256 of every file) is generated by `make_u4_manifest.py`.

## Validation strategy

Host tests (real source tree) → no_std metadata compile → static audit → kernel builds (default, UEFI, high-half, U3,
U4) → QEMU boots (positive path, six probes with the *hardware's* first-fault vector/error code from `-d int`,
regressions) → earlier-milestone regressions (H2, U3, audits) → patcher tests. CI re-runs everything on the pinned
toolchain.
