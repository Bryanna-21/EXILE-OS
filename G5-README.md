# EUK G5 — User-mode process isolation and syscall policy overlay

**Base:** `d8a0a587dadc6faec9ebc65480ab160c858e7442` (G4 merged by PR #63)  
**Branch:** `euk/mission-g5-user-process-isolation`  
**New Rust source files:** 29 (including `mod.rs`; 28 distinct implementation modules)

## What this package adds

- Versioned ABI metadata while preserving D5 syscall numbers 0–4 and B3 IPC numbers `0x40..=0x48`.
- Per-process default-deny syscall policies keyed by kernel-issued process identity and sealed before execution.
- A G5 extension dispatcher and service handlers for ABI version, monotonic time, handle close and memory query.
- Policy-gated D5 syscall adapter and explicit routing to the existing B3 IPC dispatcher.
- Bounded user-copy and string helpers that delegate actual mapping/permission checks to D5 `UserMemory`.
- D6 capability/handle adapter contracts, rights-attenuation transfer preflight, backend-limited IPC preflight, and bounded audit recording.
- Opt-in `--g5` build support and focused host/no_std test and static-audit scripts.

## What it does not claim

This is not yet a complete end-to-end production isolation milestone. The runtime must still install the G5 policy gate at the live syscall call site, resolve each caller from the current thread, connect D6 adapters to the selected D6 service instance, and satisfy the D5 per-CPU/GS/TSS/exception-entry prerequisites. No QEMU or hardware behavior is claimed. See `G5-AUDIT.md`, `G5-VALIDATION.md` and `G5-TEST-RESULTS.md`.

## Install

1. Check out the exact base commit.
2. Extract the ZIP into the repository root without overwriting existing files.
3. Run `python3 apply_g5.py` from the repository root. The installer creates the dedicated local branch if currently on `main`, verifies the base revision and integration anchors, refuses differing existing files, applies only the required `kernel.rs`, `build.py`, and `test.py` changes, and runs `git diff --check`.
4. Run `python3 ExileKernel/scripts/audit_g5.py` and `python3 ExileKernel/scripts/test_g5.py`.
5. With the pinned toolchain available, run `python3 ExileKernel/scripts/build.py --g5` and the repository's complete `python3 ExileKernel/scripts/test.py` suite.

The installer does not stage, commit, push, or merge. It leaves those actions to the repository owner after local validation.

## Build behavior

`--g5` is opt-in and implies the existing D6 and G4 compile dependencies so D5 process/address-space/user-mode and B3/D6 modules are available. It does not change the default boot path or activate user-mode execution by itself.
