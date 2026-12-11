# GUARDIAN A1 — Boot Trust Foundation

Status: implemented, host-tested, **not wired into the kernel** (see §9).
Scope: milestone A1 only. Nothing from A2 or later phases exists.

Everything below describes what the code in `ExileKernel/src/guardian/boot/`
does today. Where something is *not* done, it says so.

## 1. Architecture

```
guardian/mod.rs                 root; declares only `boot`
guardian/boot/
  error.rs         BootTrustError (Copy, no payloads, no secrets)
  validation.rs    checked address/size/alignment/entry/metadata helpers   (private module)
  digest.rs        DigestAlgorithm, Digest, ct_eq, DigestProvider, SHA-256
  signature.rs     SignatureAlgorithm, Signature, SignatureVerifier,
                   FailClosedVerifier, verify_signature, signed-statement format
  public_key.rs    KeyId, PublicKey (starts Untrusted), KeyUsage, TrustStatus
  trust_anchor.rs  TrustAnchor, provisioning evidence, EnrollmentToken, registry
  key_store.rs     KeyStore: fixed capacity, enroll/revoke/lookup
  image.rs         ImageDescriptor (validated at construction), VerificationMetadata
  integrity.rs     descriptor-vs-bytes check, digest measure/compare       (private module)
  image_verify.rs  verify_image -> VerificationReport (staged, fail-closed)
  trust.rs         TrustMachine / TrustState
  boot_config.rs   BootSecurityConfig (immutable, validated), RawBootConfig
  boot_measurement.rs  MeasurementLog (bounded, append-only, hash-chained)
  policy.rs        BootPolicy, BootDecision, BootTrustSession
  handoff.rs       cross-check against BootInfo v1 / Multiboot bounds
  tests.rs         host tests (cfg(test) only)
```

Dependency direction (no cycles in behaviour): `validation`/`error` ← `digest`,
`signature`, `public_key` ← `trust_anchor`, `key_store`, `image` ← `integrity`
← `image_verify` ← `trust`, `boot_measurement` ← `policy`. `handoff` depends on
`image` and on the **existing** `crate::bootinfo`, `crate::boot_foundation`,
`crate::memmap_norm`.

Constraints honoured: `no_std`, no `alloc`, no external crates, no `Cargo.toml`,
no `unsafe`, no `unwrap`/`expect`/`panic!` in production code, all storage is
fixed-size arrays.

## 2. Trust chain

```
 trust anchor root key   (trusted because of something OUTSIDE the kernel)
        │ signs an enrollment statement for each key
        ▼
 image-signing key       (enrolled in a KeyStore, status Trusted, revocable)
        │ signs a statement binding {format, security version, size,
        │                           identity, digest algorithm, digest}
        ▼
 kernel image bytes      (digest recomputed and compared in constant time)
```

A link is only as strong as the one above it. A1 implements the structure and
all checks between links; it cannot create the first link (§5, §11).

## 3. Image-verification process

`verify_image(desc, bytes, config, keys, digests, verifier) -> VerificationReport`

| Stage | Bit | Check |
|---|---|---|
| config | `STAGE_CONFIG` | configuration passes `validate()` |
| descriptor | `STAGE_DESCRIPTOR` | descriptor re-validated; byte length equals `desc.size()` |
| format | `STAGE_FORMAT` | format accepted by config |
| (evidence) | — | digest, signature and signer all present, else `MissingEvidence`; version ≥ configured floor, else `VersionTooOld` |
| digest | `STAGE_DIGEST` | expected digest well-formed and algorithm accepted; digest recomputed by a provider that really implements it; constant-time compare, else `DigestMismatch` |
| signature | `STAGE_SIGNATURE` | signature algorithm accepted; signer found in the key store as **Trusted** and an **ImageSigning** key (revoked → `RevokedKey`, unknown → `UnknownKey`); verifier supports the algorithm; verifier accepts the signed statement |

`VerificationOutcome::Verified` requires all five stage bits. The report starts
as a failure and is only upgraded at the very end; a final defensive check
downgrades any `Verified` without all bits. A `VerificationReport` has private
fields and no public constructor, so code outside `image_verify` cannot
fabricate one, and `TrustMachine::mark_verified` accepts nothing else.

The loader/caller supplies the image bytes as a slice. A1 never maps, copies or
dereferences a physical address — verification is separate from loading.

A **digest alone is never treated as authenticity**: it only shows the bytes
equal what the (untrusted) metadata names.

## 4. Supported algorithms

| Kind | Identifier | Status in A1 |
|---|---|---|
| Digest | SHA-256 | **Implemented** in-tree from FIPS 180-4; checked against NIST/FIPS vectors and independent `hashlib` references; **not independently audited** |
| Digest | SHA-384, SHA-512 | Identifier and length only. No implementation → `UnsupportedAlgorithm` |
| Signature | Ed25519 | Identifier, key/signature sizes only. **No verifier** |
| Signature | ECDSA P-256/SHA-256 | Identifier, key/signature sizes only. **No verifier** |

A1 contains **no public-key cryptography**. The production verifier,
`FailClosedVerifier`, reports support for nothing and rejects everything with
`UnsupportedAlgorithm`. Consequence: with the code as shipped, **no image can
reach `Verified`** and no key can be enrolled. That is deliberate (fail closed).
To make verification real, plug an independently reviewable `no_std` Ed25519 or
P-256 implementation in behind `SignatureVerifier`; nothing else needs to change.
Adding such a dependency needs the repository owner's approval (dependency policy).

The signed statement is domain-separated: image statements start with
`EXILE-GUARDIAN-A1-IMAGE-V1\0`, enrollment statements with
`EXILE-GUARDIAN-A1-ENROLL-V1\0`, so one cannot be replayed as the other.
Release tooling can obtain the exact bytes from `image_statement_bytes` and
`enrollment_statement_bytes`.

## 5. Trust-anchor management

* A `TrustAnchor` is built only by `TrustAnchor::provision(id, root_key, evidence)`.
  Evidence `None` is refused; `EmbeddedInKernelImage` is refused (a key compiled
  into the image proves nothing — an attacker who can replace the image can
  replace the key); only `External(VerifiedFirmware | VerifiedBootloader |
  OfflineCeremony)` is accepted. The enum records an asserted origin, not proof: until a
  verified loader/firmware handoff exists, production code cannot call the internal
  test-only constructor and no trust anchor can be provisioned in production.
* **How trust is established outside the kernel.** The root key must arrive via
  something the kernel does not control: firmware that verified it (e.g. a
  Secure Boot database entry), a bootloader stage that was itself verified
  before running, or an offline signing ceremony whose output the loader
  delivers. A1 **cannot check** that claim; the out-of-kernel stage asserts it
  and the claim is recorded in the anchor. **Neither the current Multiboot nor
  the current UEFI loader supplies such evidence, so no production path can
  provision an anchor today.** That is an integration prerequisite, not a
  default.
* Enrollment is never automatic. `TrustAnchor::authorize_enrollment` requires
  the root key's signature over the exact key record (anchor id, key id,
  algorithm, usage, version, key bytes) and returns a single-use
  `EnrollmentToken` that **carries the authorised key**. `KeyStore::enroll`
  consumes the token and enrolls exactly that key — there is no parameter
  through which a different key could be substituted — and only into the store
  bound to the same anchor id.
* `KeyStore` holds at most `MAX_KEYS` (8). Duplicate id **or** duplicate key
  material is rejected (revoked entries included, so a revoked key cannot be
  re-enrolled). Entries are never replaced or removed. Revocation is permanent
  and idempotent. Lookup is a deterministic linear scan.
* `TrustAnchorRegistry` holds at most `MAX_TRUST_ANCHORS` (4); duplicate anchor
  id, root key id or root key material is rejected; anchors can be revoked, and
  a revoked anchor cannot authorise enrollment.
* Keys are public-key metadata only (`KeyId`, algorithm, length, usage, status,
  version). No private key exists anywhere in A1.

## 6. Boot configuration

`BootSecurityConfig` is parsed once from `RawBootConfig` (or built with
`verified(...)` / `measure_only(...)`) and is immutable afterwards.

* `Default` is verification-required + secure-mode-required with **nothing
  accepted**, which `validate()` rejects: a missing configuration can never
  become permissive, and `BootTrustSession::new` refuses it.
* Rejected as contradictory or malformed: empty format or digest sets; unknown
  mask bits; verification required with no signature algorithm; unknown
  recovery id; measure-only combined with secure mode, signatures, recovery or
  a version floor; secure mode combined with `RecoveryPolicy::AllowRestricted`.
* `verification_required = false` is an explicit **measure-only** mode. It
  digests the image but can never produce `Verified`; the boot ends `Restricted`.
* `min_security_version` gives a rollback floor (`VersionTooOld`).
  A1 has no persistent counter; the floor comes from configuration only.

## 7. Verification-failure behaviour

States: `Uninitialized`, `PendingVerification`, `Verified`, `Rejected`,
`Restricted`, `RecoveryRequired`. The complete transition table:

```
Uninitialized       -> PendingVerification
PendingVerification -> Verified | Rejected | Restricted
Rejected            -> RecoveryRequired
RecoveryRequired    -> Restricted
```

Everything else returns `InvalidTrustTransition`. `Verified` and `Restricted`
are terminal. `Verified` is reachable only with a verified report. A rejected
boot can never become `Verified`; recovery from rejection means a **new boot
attempt with new evidence** (a new `BootTrustSession`).

`BootTrustSession::evaluate` (one image per session) maps outcomes to
`BootDecision`:

| Outcome | Recovery policy | Decision | End state |
|---|---|---|---|
| Verified | any | `Proceed` | Verified |
| NotVerified (measure-only config) | Disabled | `ProceedRestricted` | Restricted |
| Failed(e) | `Disabled` | `Halt(e)` | Rejected |
| Failed(e) | `OperatorRequired` / `AllowRestricted` | `RecoveryRequired(e)` | RecoveryRequired |

* Every failure rejects, including `UnsupportedAlgorithm`; there is no
  "continue anyway" variant.
* Recovery never verifies anything and never boots the failed image as trusted.
  `choose_restricted_recovery()` is an explicit operator call, allowed only in
  `RecoveryRequired`, only under `AllowRestricted`, recorded in the log, and
  yields `Restricted` (no trust claim).
* No trust-on-first-use, no allow-all mode, no automatic enrollment.
* Before starting, the session requires room in the measurement log for every
  record the evaluation can write (`RECORDS_PER_EVALUATION` = 5). If there is
  not, it halts with `CapacityExhausted` and the state stays `Uninitialized`.

## 8. Measurements

`MeasurementLog` (32 records) records image digest + identity, verification
result, the anchor consulted, and every state transition. It is append-only
(no mutable access, no removal, no clear); a full log returns
`CapacityExhausted` and never overwrites. Records are chained with SHA-256 so
`verify_chain()` detects accidental corruption.

It is **not** attestation: there is no TPM or hardware root, the chain head
lives in ordinary kernel memory (anyone who can write that memory can recompute
it), and a measurement is not proof of authenticity.

## 9. Existing bootloader compatibility and integration boundaries

Observed in the repository (inspected, unchanged):

* Multiboot path: `kernel_main(magic: u32, info: u32)` in `kernel.rs`; there is
  **no BootInfo** on this path.
* UEFI path: `euk_uefi_entry` → `kernel_main_uefi(info_paddr: u64)`, which runs
  `boot_foundation::ValidatedBoot::validate` and `uefi_boot::check_kernel`,
  then the shared boot tail. Boot contract: BootInfo v1.

A1 changes none of this: no edit to `kernel.rs`, `Kernel/`, entry assembly, the
UEFI loader, bootinfo, or any script/workflow (`git status` shows only the new
`ExileKernel/src/guardian/` directory). `kernel.rs` does not declare `mod guardian`
and nothing calls A1.

`handoff.rs`:
* BootInfo path — `validate_bootinfo_handoff` reuses the existing
  `ValidatedBoot::validate` (which runs `BootInfo::validate`), re-runs
  `BootInfo::validate`, then checks: kernel bounds page-aligned and non-empty;
  image load range inside the reported kernel range; BootInfo `kernel_entry`
  equals the descriptor entry and lies in the executable region; the memory-map
  array, framebuffer (if flagged) and RSDP (if flagged) do not overlap the kernel
  range; all arithmetic checked (overflow → `AddressOverflow`).
* Multiboot path — A1 does **not** build a BootInfo. The caller passes a
  `MultibootHandoff { kernel_start, kernel_end, entry }` (values the Multiboot
  path already has) which is checked the same way.
* A1 does not require the memory map to mark the kernel range reserved (the
  existing code reserves it explicitly via `protect(...)`), and does not check
  CPU architecture (BootInfo supports more than x86-64).

**Where GUARDIAN will eventually initialise (design only, not implemented):**
after the existing validation and kernel-range reservation — on UEFI after
`ValidatedBoot::validate` + `check_kernel` and the physical-memory reservation;
on Multiboot after the equivalent `protect(kernel_start, kernel_end, ...)`
setup — and before the shared boot tail starts services. That needs an explicit
authorisation to add `mod guardian;` to `kernel.rs`.

**Important limit of in-kernel verification.** By the time `kernel_main` runs,
the kernel is already executing. A kernel cannot establish its own trustworthy
origin: if the loader or firmware that ran it was compromised, so is any check
the kernel performs about itself. A1's guarantees therefore rest on (a) the
verifying code being reached from a stage that was itself verified, and (b) A1
being used to check images the kernel loads *next* or to re-check evidence
handed over by a verified loader. Real boot-time enforcement needs the
verification (or a verified measurement) to happen in the loader/firmware
before handoff. This is not solved by A1.

## 10. Verification commands

The repository has no `Cargo.toml`; `scripts/test.py` builds generated crate
roots with `rustc`. A1 is not wired into `scripts/test.py` (that would modify an
existing file outside the 20-file scope), so use a generated root.
Set `REPO` to the repository root and pick a scratch directory `OUT` outside it.

```sh
REPO=/path/to/EXILE-OS ; OUT=$(mktemp -d)
K=$REPO/ExileKernel/src

# Host tests (A1 + the existing modules the root pulls in)
cat > $OUT/host_root.rs <<EOF
#[path = "$K/memory.rs"] pub mod memory;
#[path = "$K/bootinfo.rs"] pub mod bootinfo;
#[path = "$K/range.rs"] pub mod range;
#[path = "$K/memmap_norm.rs"] pub mod memmap_norm;
#[path = "$K/boot_foundation.rs"] pub mod boot_foundation;
#[path = "$K/guardian/mod.rs"] pub mod guardian;
EOF
rustc --edition=2024 --test $OUT/host_root.rs -o $OUT/a1-tests && $OUT/a1-tests guardian::

# no_std compile check, warnings are errors
{ echo '#![no_std]'; cat $OUT/host_root.rs; } > $OUT/nostd_root.rs
rustc --edition=2024 --crate-type=lib --emit=metadata -D warnings $OUT/nostd_root.rs -o $OUT/a1.rmeta

# Existing suite (needs the pinned Rust 1.91.1 for its bare-metal steps)
python3 $REPO/ExileKernel/scripts/test.py
```

Static audit used for this milestone: grep the production files (everything
except `tests.rs`) for `unsafe`, `unwrap`, `expect`, `panic!`, compound
arithmetic assignments and `as` casts; remaining arithmetic is limited to
compile-time constants, enum-discriminant bit shifts and the fixed SHA-256
schedule indices. Two host tests also assert that the test verifier does not
appear in production sources and that no production source contains `unsafe`.

## 11. Known limitations

1. **No signature implementation.** Nothing can reach `Verified`; no key can be
   enrolled. Prerequisite: an approved, reviewable `no_std` Ed25519/P-256
   implementation behind `SignatureVerifier`, plus real test vectors.
2. **No way to provision a trust anchor in production.** Prerequisite: a
   verified loader/firmware stage that delivers the root key and says so.
3. **No Secure Boot integration.** No firmware db/dbx, no signed loader, no
   shim. Nothing here claims Secure Boot.
4. **Self-verification limit** (§9): in-kernel checks do not protect against a
   compromised earlier stage.
5. SHA-256 is an unaudited in-tree implementation (vector-tested). SHA-384/512
   are not implemented.
6. Measurement log is software-only and in kernel memory; not attestation.
7. No anti-rollback counter in persistent storage; only a configured floor.
8. No runtime kernel-integrity monitoring (later milestone).
9. Verification time is proportional to image size and not constant-time
   with respect to length (length is public); only the digest comparison is
   constant-time.
10. Not wired into `kernel.rs`; not exercised by any QEMU or hardware boot.
