# GUARDIAN A1 — clean overlay delivery report

## Target
- Repository: `Bryanna-21/EXILE-OS`
- Base branch: `main`
- Inspected base commit: `c219873873f353f512c431cb226e116cd4858243`
- Proposed branch: `feat/guardian-a1-boot-trust`
- Scope: GUARDIAN A1 boot-trust foundation only.

## What this package changes
- Adds the 18 Rust files under `ExileKernel/src/guardian/`.
- Adds A1 design and threat-model documentation.
- Adds a dedicated GitHub Actions workflow, integrity audit, and host/no_std test runner.
- Adds `ExileKernel/GUARDIAN_A1_MANIFEST.json` with SHA-256 and byte counts.
- Does not modify any existing repository file.

## Security correction
`TrustAnchor::provision` is now compiled only under `cfg(test)` and is absent from production builds. `ExternalSource` is only an asserted provenance label, not cryptographic proof. Since the current loaders do not deliver authenticated trust-anchor evidence, production code has no way to create a trusted anchor by supplying that label. The production verifier remains fail-closed and rejects all signatures.

## Deliberately not integrated
- No `Kernel/` changes.
- No `ExileKernel/src/kernel.rs` changes; GUARDIAN remains undeclared and dormant.
- No boot-path activation, Secure Boot claim, hardware interaction, or trust-anchor provisioning path.
- No external crates, Cargo manifest, or dependency changes.

## Validation boundary
Performed during package construction:
- ZIP integrity (`ZipFile.testzip`) and original archive SHA-256 inventory check.
- File inventory and SHA-256/byte-count regeneration.
- Static scope checks against the inspected GitHub `main` tree.
- Static fail-closed checks, including constructor visibility and production/test verifier separation.

Not performed here:
- Rust compilation, rustfmt, host execution, full repository tests, QEMU, or hardware tests. No Rust toolchain was installed locally.
- GitHub Actions has not run because this overlay has not yet been pushed.

The included workflow pins Rust 1.91.1 on the GitHub-hosted runner and runs the no_std compile, host tests, and additions-only/integrity audit. A1 is not accepted until those Actions checks pass.

## Apply and push
1. Create a clean checkout of `Bryanna-21/EXILE-OS` at current `main` in a separate directory. Do not use or overwrite the existing working workspace.
2. Copy the contents of this package's `overlay/` directory into that clean checkout, preserving paths.
3. Confirm the only new paths are those listed in `ExileKernel/GUARDIAN_A1_MANIFEST.json`.
4. Create branch `feat/guardian-a1-boot-trust`.
5. Commit the overlay and push the branch. Do not merge until GitHub Actions is green and the diff is reviewed.

The package is prepared for GitHub Actions verification; it is not represented as Rust-verified or CI-passed.
