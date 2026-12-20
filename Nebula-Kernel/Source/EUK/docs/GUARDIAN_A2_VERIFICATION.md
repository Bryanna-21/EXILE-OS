# GUARDIAN A2 — Verification

All commands run from the repository root.

## Reproducing the checks

```sh
# 1. Manifest hashes, inventory, protected paths, static rules
python3 Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py

# 2. no_std compile (warnings denied) and A2 host tests
python3 Nebula-Kernel/Source/EUK/scripts/test_guardian_a2.py

# 3. A1 regression: no_std compile and A1 host tests
python3 Nebula-Kernel/Source/EUK/scripts/test_guardian_a1.py

# 4. Existing dependency gate and script syntax
python3 Nebula-Kernel/Source/EUK/scripts/audit.py
python3 -m compileall -q Nebula-Kernel/Source/EUK/scripts

# 5. Patch integrity
git diff --check "$(git merge-base origin/main HEAD)"
```

`audit_guardian_a2.py` resolves its base from `--base`, then
`GUARDIAN_A2_BASE`, then `git merge-base HEAD origin/main`. With no diff
against the base (after the overlay is merged) it runs in post-merge mode:
hash and static checks only.

## What the A2 audit checks

* Manifest: valid JSON, no duplicate paths, every file exists, byte length and
  SHA-256 match, inventory equals the expected A2 set.
* The manifest deliberately excludes itself, the audit script, `audit_j1.py`
  and `audit_j2.py`, so no file hashes itself.
* Diff against base: additions equal the expected A2 files; the only modified
  files are `audit_j1.py` and `audit_j2.py`, and each must equal its base
  version with exactly the documented allowlist line inserted.
* Protected paths unchanged: `Kernel/`, `Nebula-Kernel/Source/EUK/src/kernel.rs`,
  `Nebula-Kernel/Source/EUK/src/guardian/`, the A1 manifest, scripts, report and workflow,
  `build.py`, `J2_MANIFEST.json`. Every A1 source and script entry must still
  match its hash in `GUARDIAN_A1_MANIFEST.json`. A1 documentation, report and
  workflow entries have drifted on `main` since A1 merged (a repository-wide
  documentation archive); for those the audit only requires that A2 did not
  change them, and it prints a note.
* No file outside the guardian trees references `guardian_a2` or declares
  `mod guardian;`; `build.py` does not mention GUARDIAN; no `Cargo.toml` or
  `Cargo.lock`.
* Production Rust: at least 16 substantive files; no `unsafe`, `unwrap`,
  `expect`, panics, asserts, `loop`, `std::`, `Vec`, `Box`, `alloc::`,
  `extern crate`; imports only from `super::`, `core::` and A1's public
  boot API; `#[cfg(test)]` appears only on the two test module declarations
  and one journal test helper.
* Dormancy and structure: the monitor starts `Dormant` and activates only from
  a `Grant`; `Grant` fields are private; no transition leaves `Compromised`
  except to `Revoked`.
* Hygiene: no empty files, stub text, CRLF, tabs, trailing whitespace,
  or missing final newline.

## Results recorded for this delivery

Base: `main` at `4cc3796aaeb459ed12997bbe2aea9b071076e8f8` (includes the merged
A1). Environment: rustc 1.97.0 on Linux. The repository pins Rust 1.91.1 for
CI; that toolchain was not available here, so results below are for 1.97.0.

| Check | Result |
|---|---|
| A2 `no_std` library compile, `-D warnings` | passed |
| A2 host tests (`guardian_a2::`) | 63 passed, 0 failed |
| Whole generated crate (A1 + A2 + linked modules) | 191 passed, 0 failed |
| A1 regression (`test_guardian_a1.py`) | no_std compile passed; 128 passed, 0 failed |
| Clippy on A2 (production and tests) | no warnings in A2 files |
| `rustfmt --edition 2024 --config skip_children=true --check` on A2 files | passed (rustfmt from 1.97.0) |
| `audit.py` (no Cargo manifest, licence gate) | passed |
| `audit_guardian_a2.py` | passed |

Mutation checks (manual, one change at a time, each reverted): allowing
`Compromised -> Trusted`; letting audit-only allow Compromised regions;
making every measurement match the baseline; letting the journal overwrite
unread critical events; removing the compare-and-swap check; ignoring the
Restricted ceiling. Each was caught by at least one test. Making the handoff
accept `Rejected` did not compile (the state match is exhaustive).

## Not run

* The pinned Rust 1.91.1 toolchain, and the GitHub Actions workflow itself.
* The bare-metal kernel build, QEMU boot tests, and any hardware.
* The full `scripts/test.py` suite (it requires the pinned toolchain).
* `audit_h5.py`, `audit_i1.py`, `audit_j2.py` and `audit_j3.py` to completion.
  On `main`, these need documentation files that CI restores from a separate
  archive repository (`.github/actions/restore-archived-docs`); the archive was
  not reachable from this environment. They already fail locally on the base
  for that reason, with or without A2. For `audit_j1.py` and `audit_j2.py` the
  allowlist check that A2 affects was confirmed directly (see below).
* Any signature verification: A1 has no signature implementation.

## Audits on the base commit

Without A2, locally: `audit_j1.py`, `audit_j4.py`, `audit_j5.py` pass;
`audit_j3.py`, `audit_u3.py`, `audit_u4.py`, `audit_i1.py`, `audit_h5.py`
fail (missing or changed archived documentation), and
`audit_guardian_a1.py` fails (the A1 workflow file changed on `main`). The
A2 workflow does not run these.

## The two changes outside the A2 tree

`Nebula-Kernel/Source/EUK/scripts/audit_j1.py` and `Nebula-Kernel/Source/EUK/scripts/audit_j2.py` each
get one extra line after their existing
`allowed = allowed + ("Userland/Services/StorageMonitor/main.cpp",)` line,
adding the six A2 path prefixes, exactly as A1 did for its paths.

Reason: both scripts fail any changed path outside their allowlist. On the
base, `audit_j1.py` passes; with the A2 files added and no edit, it reports 29
`unauthorized changed path` errors (and `audit_j2.py` reports the same 29
paths). With the edit, `audit_j1.py` passes and `audit_j2.py` reports none of
them. The edits only extend allowlists and are verified by
`audit_guardian_a2.py` to be exactly that line.
