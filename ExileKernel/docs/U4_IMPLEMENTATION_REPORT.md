# EUK U4 — Implementation Report

Mission: trap and fault readiness for the opt-in high-half kernel (`build.py --high-half --u4`).
Scope and inventory: `docs/U4_IMPLEMENTATION_PLAN.md`. Design: `docs/U4_HIGH_HALF_TRAPS.md`.

## 1. Purpose and justification

`build.py` refused `--high-half --traps`, so the high-half kernel had no IDT and every fault, including U3's
guard-page overflow, was an undiagnosable triple fault; `stacks::install_bsp` could not accept high-half IST stacks.
U4 proves the trap objects are correctly mapped in the *live* U2 tables, loads the existing trap machinery, and names the
cause of every fatal kernel fault. No new subsystem was invented; H1/H2/H3, U2, U3, `idt`, `gdt`, `exceptions.S` are reused unchanged.

## 2. Verified baseline

* Upstream main: `b08e117f3d87be5bb3dbb26a4236ddc9144030ba`. U4 pre-delivery baseline: `09bc964c134ad9615a3ea88cafdeec8bf4b5aad9` (the pushed U3/U2/H3 integration repair branch).
* Tracked tree clean at start; no untracked files; branch `repair/euk-u3-h3-integration-2026-12-07`; U4 is delivered as a guarded overlay on this exact commit.
* **Baseline defect found and repaired (outside U4's own area, minimal):** upstream main did not build at all — `src/h3/mod.rs`
  re-exported the private `coordinator::AllocationId` (`E0603`). Fixed by re-exporting `record::AllocationId` (one import
  line; H3 logic untouched). This is part of the baseline commit, not of the U4 payload; it is reported because H3 is protected.

## 3. Files

24 new files, 5 modified, plus `u4_manifest.json` (SHA-256 of every file). Full table with purpose, dependencies and
validation: plan §"File inventory". Modified: `src/kernel.rs` (cfg-gated hooks; `trap_selftest` no longer runs in
high-half builds), `scripts/build.py` (`--u4`, `--u4-probe`, explicit rejections), `src/stacks.rs` and `src/traps.rs`
(read-only layout accessors; no behaviour change), and `src/h3/tests.rs` (one test-only `ReclaimPolicy` trait import).

Integration points: `hh::activate` → `u4_run` (before U3's self-test); `trap_dispatch_body` prints one extra line after the
unchanged C2 report, only for fatal traps; `traps::init_bsp(u64::MAX)` after the U4 preflight.

## 4. Invariants preserved

H1 sole allocator (U4 allocates nothing; audit rejects allocator identifiers in U4 code). H2 and H3 production logic are untouched; the only H3 change is a host-test trait import required by CI. U2 layout and
U3 geometry untouched. Syscall ABI, gate/descriptor encodings, handler stubs, boot assembly, linker scripts, UEFI loader,
`Kernel/` untouched (`audit_u4.py`). No `Cargo.toml`. Opt-in: default, UEFI and plain high-half images have byte-identical
`.text` and `.data` to the baseline (see §6); only `.rodata` differs by two bytes (panic `Location` line numbers in
`kernel.rs`). Safety checks were not weakened: `init_bsp(u64::MAX)` removes the identity-map bound only for `--u4` builds and
the stricter per-page rights check is mandatory before it.

## 5. Test and audit results (reported by the original implementation session)

Original implementation environment: host rustc 1.97 with `EUK_ALLOW_UNPINNED_RUSTC=1 EUK_TARGET=host`; the pinned 1.91.1 was CI-only. These results are retained as provenance and were not independently reproduced during this packaging correction.

| Command | Exit | Result |
|---|---|---|
| `python3 scripts/test_u4.py` | 0 | 32 U4 tests (169 total in the harness binary incl. H2/U2), `-D warnings`; no_std metadata compile of U4 + traps/stacks/frame/gdt/idt |
| `python3 scripts/test_apply_u4.py` | 0 | 17 patcher scenarios PASS |
| `python3 scripts/u4_qemu_test.py` | 0 | 34 checks PASS (see §7) |
| `python3 scripts/test_u3.py` | 0 | PASS (regression) |
| `python3 scripts/audit_u3.py` | 0 | PASS (regression) |
| `python3 scripts/test_h2.py`, `audit_h2.py` | 0, 0 | PASS (regression) |
| `git diff --check` | 0 | clean |
| `python3 scripts/test_u2.py` | **1 (historical)** | Standalone harness places `#![no_std]` below crate root; not run by the corrected U4 workflow because U2 tests are included in `test_u4.py`'s combined harness |
| `python3 scripts/test_h3.py` | pending CI | Delivery adds the missing `ReclaimPolicy` trait import; CI must confirm the H3 suite now passes |

Final `audit_u4.py`, manifest verification and the patcher end-to-end run are recorded in `verification-log.txt` inside the
delivery zip (they depend on this report's final hash, so they are run last).

Host test coverage (all in `src/u4/tests.rs`, against the real U2 segment/walk/transaction code and the real `kstack` pool):
normal paths; invalid inputs (undefined error-code bits, malformed objects); boundaries (segment edges, guard edges, slot
edges, window end); exhaustion (object-set capacity); partial init (each lifecycle step failing leaves the phase unchanged);
rollback/corruption (PTE corruption of any page of an object, upper-level missing); cleanup (not applicable: U4 owns no
resources); repeated operations (1000 identical diagnoses); invalid lifecycle transitions; ownership violations (user/NX/RW
rights on trap objects and handlers); integration with real page tables built through U2 `with_txn`/`map_page`; regression of
earlier milestones (the same harness runs the H2/U2 tests).

## 6. Builds

The measurements below are historical results from the original implementation baseline `e059c3f9`. They have not been remeasured against the rebased delivery baseline `09bc964c`; the corrected CI workflow must validate the current branch.

| Build | Exit | Multiboot check |
|---|---|---|
| default `--test-exit` | 0 | yes |
| `--uefi` | 0 | n/a |
| `--traps` | 0 | yes |
| `--high-half` | 0 | yes |
| `--high-half --u3` | 0 | yes |
| `--high-half --u4` | 0 | yes |

Default build vs baseline: `.text` and `.data` SHA-256 identical (`8d4b2f007a73…`, `74ba619a2af3…`); high-half likewise
(`91b38a325be4…`, `120a4f85f084…`). Warnings emitted by the kernel build are pre-existing categories (unused items, function-cast lint).

## 7. QEMU (historical original-baseline results; not rerun for the rebased delivery)

The original implementation session reported real GRUB/Multiboot boots under TCG/q35 with `-d int` for hardware first-fault.

Positive path (original implementation order): U2 activation → `EUK: U4 preflight ok objects=7 …` → IDT/GDT/TSS loaded in the high half → `int3` returned → `EUK: U4 selftest ok` → U3 self-test → QEMU exit 33. The corrected QEMU script now asserts that both U4 and U3 self-tests complete. Probes (each fatal, exit ≠ 33, diagnosis line asserted, hardware first fault asserted where a #PF):

| Probe | Diagnosis | Hardware first fault |
|---|---|---|
| text_write | write-to-text / kernel-text | #PF e=0x3 |
| rodata_write | write-to-read-only / kernel-rodata | #PF e=0x3 |
| data_exec | execute-non-executable / kernel-data | #PF e=0x11 |
| null | null-dereference / null-page | #PF e=0x0 |
| gp | general-protection | (not asserted) |
| boot_overflow | stack-overflow / boot-stack-guard (via #DF on its IST stack) | (not asserted) |

Regressions: U3-only, plain high-half, default and `--traps` images unchanged; four flag-rejection cases rejected.
U3-slot overflow classification (`slot=N`) is covered by host tests (real `kstack` pool) but **not** by a QEMU probe.

Status vocabulary — Implemented: all modules. Integrated: kernel.rs/build.py behind `--u4`. Host-tested: yes. no_std-compiled:
yes (host rustc 1.97, metadata; pinned 1.91.1 on `x86_64-unknown-none` is CI-only). QEMU-tested: yes (TCG). Hardware-tested: **no**.

## 8. Known limitations / unresolved

* GitHub push and CI could not be done from this session (no GitHub credential; the proxy rejected the repo). `.github/workflows/euk-u4.yml`
  has **not yet been executed for this corrected delivery**. The U4 changes are not pushed; this archive is an overlay for the existing repair branch.
* Pinned Rust 1.91.1 results are unverified; all runs here used rustc 1.97.
* Known harness limitation: standalone `test_u2.py` fails because its generated crate places `#![no_std]` below the crate root; U2 tests are exercised inside `test_u4.py`'s combined host harness. `boot_test.py`
  stops at the `vm_selftest` case on the baseline too.
* IST stacks are static `.bss` without guard pages; single CPU only; all faults fatal; no hardware testing; UEFI/SMP/IRQ not covered.
* The delivery zip's own SHA-256 cannot be inside the zip; it is given in the hand-off message.

## 9. Apply and validate

```
powershell -ExecutionPolicy Bypass -File .\U4-APPLY.ps1 -RepoPath <EXILE-OS checkout>
cd <checkout>/ExileKernel
Use the pinned CI toolchain; local Windows validation is not claimed for this package.
python3 scripts/test_u4.py && python3 scripts/audit_u4.py && python3 scripts/u4_qemu_test.py
```
The target checkout must be commit `09bc964c134ad9615a3ea88cafdeec8bf4b5aad9` on `repair/euk-u3-h3-integration-2026-12-07`. The delivery PowerShell applier checks exact hashes for the four existing integration files and applies narrow anchored edits to `kernel.rs`/`build.py`, preserving branch-specific U3 changes. `audit_u4.py` needs full git history for `09bc964c134ad9615a3ea88cafdeec8bf4b5aad9` and `b08e117f3d87be5bb3dbb26a4236ddc9144030ba`.


## Packaging correction

The supplied archive referenced a baseline commit that was not present on GitHub and its full-file patcher expected `kernel.rs` and `build.py` hashes from a different tree. The corrected delivery package uses the pushed baseline above and a PowerShell applier that merges U4 hooks into the current U3 repair sources rather than replacing those files. It also adds the missing `ReclaimPolicy` import to H3 host tests. This packaging pass did not rerun Rust compilation or QEMU; the dedicated GitHub Actions workflow is the required release gate.
