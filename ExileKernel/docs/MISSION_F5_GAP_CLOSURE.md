# Mission F5 — gap closure and validation

Baseline: `origin/main` at `006f43dd` (F2 hardening, F3 hardware VM, F4 address-space layer, H1/H2/U2).
Scope inspected: every Rust source under `src/e3`, `src/e4`, `src/h2`, `src/vm_selftest.rs` (98 files), the
Mission F docs, manifest, and the F build/test scripts. Evidence level is stated per item; nothing here is
QEMU or hardware evidence.

## Gap inventory and disposition

| # | Gap found | Disposition |
|---|---|---|
| 1 | The Mission F host harness (`test_f4.py`, and the Mission F section of `test.py`) did not compile: `e3::vm::h2_provider` needs `crate::h2`, which the harness omitted. CI's first step could not pass, so the post-delivery F4 hardening had never run. | **Repaired**: `h2` added to both harnesses. |
| 2 | After #1, the `-D warnings` no_std check failed on H1's crate-private `frame_alloc` handoff APIs, unused without `phys_handoff`. | **Repaired**: module-scoped `#[allow(dead_code)]` on `frame_alloc` in the harness only (same as `kernel.rs`/`test_h2.py`). |
| 3 | `scripts/mission_f_manifest.json` listed 20 of ~100 Mission F files and still claimed "validation NOT RUN"; `mission_f_check.py` scanned only `mission_f/`, ignored orphans, and did not check `unsafe`. | **Rewritten**: the check now verifies module wiring (no orphan or dangling `mod`), manifest == files on disk, CR3/invlpg/MSR/asm tokens over all F sources (allow-list: `e3/vm/x86_64.rs`), and a safety justification for every `unsafe`. Negative checks (injected `mov cr3`, orphan file, unjustified `unsafe`) are each rejected. |
| 4 | Missing safety contracts: `MappedWindowBackend::new` (`pub unsafe fn`) had no `# Safety`; `LocalTlb::{read_cr3,write_cr3,invlpg}` documented preconditions only in prose; three test `unsafe` blocks had no justification. | **Repaired** (docs/comments only; no behaviour change). |
| 5 | `RootPolicy` (F1 "activation forbidden" lifecycle) was disconnected: only its own unit test used it. | **Integrated** into the boot self-test engine as a pure-model check (no new stage name or serial line, so `boot_test.py` expectations are unchanged). |
| 6 | H2 and E3 were not connected: `H2VmFrameProvider` had no `FrameSource` implementation and no tests, so a VM could not use H2-owned frames. | **Implemented** `e3::vm::h2_frame_source::H2FrameSource` (+ `FrameLease::new` restricted to `e3::vm`, `FrameSourceError::Ownership`); tests for `H2VmFrameProvider` added. |
| 7 | No reference-model test covered 2 MiB map/unmap/split mixed with 4 KiB operations under injected faults. | **Added** `tests/huge_model.rs` (10 seeds x 160 steps, six fault channels). Mutation check: breaking table pruning in `unmap_2m` makes it fail. |
| 8 | No test ran an F4 `AddressSpace` over H2-owned frames. | **Added** two e4 tests (scrubbed population, destroy, H2 audit/shutdown, allocator restored; H2 exhaustion mid-population rolls back). |
| 9 | `test_f3_config.py` asserted a literal `build.py` string that no longer matched after G2/G3 began implying `--pci`. | **Repaired** (asserts the real invariant: `--pci` still sets `euk_pci`). |
| 10 | Unused-re-export warnings (25) from F layers that are intentionally inert in the boot path, and 3 dead-field warnings in F test code. | **Closed** with narrow, commented `#[allow(unused_imports)]` on the specific `pub use` lines and `#[allow(dead_code)]` on two page-storage test structs. |
| 11 | `scripts/test.py` could not run end-to-end here (needs the bare-metal target). | **Added** `scripts/test_f5.py`: whole Mission F suite (every E3/F3/H2/F4/F5 test), group-presence guards, no_std `-D warnings`, and the static checks, with no bare-metal dependency. `test.py` also gained the new groups. |

## Remaining limitations (not closed, with reason)

* **No QEMU, bare-metal build, ELF/image verification or hardware run.** Neither QEMU/GRUB/xorriso nor
  `x86_64-unknown-none` is available in the authoring environment; the repository's CI workflow runs them.
* **Pinned Rust 1.91.1 not used**; validation ran on rustc 1.97.0 (`EUK_ALLOW_UNPINNED_RUSTC=1`).
* `H2FrameSource::release`'s "H2 refuses, handle retained" branch is implemented but cannot be provoked from
  outside H2, so it has no direct test.
* Leases carry no instance identity (pre-existing for every `FrameSource`); documented and tested as such.
* F4 limitations stand: CR3 activation is a host model, SMP shootdown is a hook, no huge-page split in F4.
* Outside Mission F and untouched: `scripts/test_u2.py` fails on rustc 1.97 (`unused_attributes` on
  `virt_addr.rs`), and six warnings remain in `smp/`, `dispatch.rs`, `virt_addr.rs`.
* The pre-existing flaky `smp::ticket_lock` test is not part of this harness.

## Deliberately inactive

Nothing here writes CR3, activates a root, or runs on the default boot path. `H2FrameSource`, the F4 layer and
the self-test stay opt-in/inert.
