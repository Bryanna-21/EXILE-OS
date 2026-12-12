# GUARDIAN A1 — Threat Model

Companion to `A1_BOOT_TRUST.md`. It states what A1 defends, against whom, and —
equally important — what it does **not** defend today. A1 as shipped has no
signature verifier (it fails closed), so several mitigations below are
*structural* (the checks exist and are tested with a test double) rather than
*cryptographically effective* until a real verifier is added.

## 1. Protected assets

| Asset | Why it matters |
|---|---|
| Kernel image bytes | Executing a modified kernel defeats every later control |
| Image metadata (format, size, identity, security version, entry, executable region) | Lets an attacker redirect execution or downgrade |
| Trust-anchor root key(s) | Root of all trust decisions |
| Image-signing keys and their revocation state | Authorise images; revocation withdraws authorisation |
| Boot-security configuration | Decides whether verification happens at all |
| Trust state (`TrustState`) | Downstream code will rely on `Verified` |
| Measurement log | Record of what happened at boot |
| Boot handoff (BootInfo v1 / Multiboot bounds) | Tells the kernel where it and its data live |

Private signing keys are **not** an A1 asset: none exist in the kernel or repository.

## 2. Trust boundaries

1. **Firmware / bootloader → kernel.** Everything the loader passes (BootInfo,
   Multiboot values, image bytes, metadata, any configuration blob) is untrusted
   input until validated. The loader itself is outside A1's control.
2. **Kernel image → A1.** Descriptor fields and verification metadata are
   attacker-influenced until verified.
3. **Out-of-kernel trust origin → trust anchor.** A source label is not proof. The A1
   provisioning constructor is compiled only for host tests and is absent from
   production builds; no production provisioning path exists until a verified loader
   supplies authenticated evidence. The only boundary that can
   create trust. A1 consumes an assertion across it; it cannot verify it.
4. **A1 public API → A1 internals.** State, keys, reports, configuration and the
   log are held in private fields; mutation goes through narrow, checked methods.

## 3. Adversaries

| ID | Adversary | Capability assumed |
|---|---|---|
| A | Malicious image supplier | Can provide any kernel image and metadata, but holds no trusted signing key |
| B | Compromised/malicious bootloader | Controls everything it passes to the kernel, and the image bytes |
| C | Key thief | Holds a once-valid signing key that has since been revoked |
| D | Downgrade attacker | Can present older, validly signed images or weaker algorithm choices |
| E | Memory-corrupting attacker | Can write kernel memory after boot (out of scope, §6) |
| F | Physical attacker | Hardware access (out of scope, §6) |

## 4. Attack surfaces

Image bytes; `ImageParams`/`VerificationMetadata`; `RawBootConfig`;
BootInfo v1 header, memory map, framebuffer/RSDP fields; Multiboot kernel
bounds and entry; trust-anchor provisioning evidence; enrollment proofs;
key identifiers and key material; measurement-log capacity; the state-machine API.

## 5. Threat assumptions

* The kernel's own code and memory are intact **while A1 runs** (no runtime
  memory-corruption defence in A1).
* Trust was established correctly outside the kernel *if* an anchor was
  provisioned. A1 only records the claim.
* Any future signature implementation is correct and independently reviewed.
* The compiler and the in-tree SHA-256 are correct (vector-tested, not audited).

## 6. Out of scope

Physical attacks (bus probing, DMA from malicious devices, cold boot, chip
swapping, flash reprogramming), side channels beyond the constant-time digest
compare, runtime kernel memory corruption, TPM/hardware attestation, firmware
compromise below the loader, and denial of service by an attacker who can simply
refuse to boot. These are **not** mitigated by A1 software.

## 7. Threats, mitigations and residual risk

### 7.1 Bootloader compromise (B)
* *Threat:* a malicious loader supplies a bad image, forged metadata, a forged
  BootInfo, or a fake "trusted" anchor claim.
* *Mitigations in A1:* bytes are digested and signature-checked against a key
  that a trust anchor enrolled; handoff is cross-checked against the descriptor
  (bounds, entry, overlaps, checked arithmetic); provisioning evidence of
  `None` or "embedded in kernel image" is refused.
* *Residual:* **high.** If the loader is compromised it can also lie about
  provisioning evidence, skip A1, or hand over a self-consistent set of
  attacker values. A1 cannot detect a lying earlier stage (see "Self-verification
  limit" in `A1_BOOT_TRUST.md`). Real protection requires verified boot of the
  loader and verification before handoff.

### 7.2 Malicious kernel images (A)
* *Mitigations:* descriptor validation (size cap, page alignment, checked
  ranges, executable region inside image, entry inside executable region);
  digest recomputed from the bytes; signature required when verification is
  required; missing digest/signature/signer → `MissingEvidence`; staged report
  never succeeds partially.
* *Residual:* **currently total in the safe direction** — with `FailClosedVerifier`
  every image is rejected. Once a real verifier exists, residual risk is the
  security of the signing process and key custody (outside A1).

### 7.3 Modified image metadata (A, B)
* *Mitigations:* the signed statement binds format, security version, size,
  identity, digest algorithm and digest; changing any of them invalidates the
  signature (tested with a test double). Size must equal the byte length.
  Descriptor entry/exec/load fields are validated and cross-checked with the
  handoff; the descriptor cannot be mutated after validation.
* *Residual:* load address and entry address are **not** inside the signed
  statement (they depend on the loader). A signed image loaded at an attacker-
  chosen valid address is accepted by A1 if the handoff is self-consistent.
  Binding the image to a load address/entry is a future decision.

### 7.4 Key substitution (A, B)
* *Mitigations:* no key is trusted because it exists; enrollment needs the root
  key's signature over the exact record; the enrollment token carries the
  authorised key and `KeyStore::enroll` takes nothing else; duplicate id or
  material is rejected; no replacement or removal; keys are domain-separated
  from images; a key compiled into the kernel is not accepted as an anchor.
* *Residual:* the root key's origin (§7.1). Until a real verifier exists no
  key can be enrolled at all.

### 7.5 Revoked signing keys (C)
* *Mitigations:* revoked keys are rejected at lookup and again in
  `verify_signature`; revocation is permanent and idempotent; a revoked key
  cannot be re-enrolled (id and material stay in the slot); a revoked anchor
  cannot authorise enrollment.
* *Residual:* revocation state is **not persistent**. It exists only in the
  in-memory `KeyStore` populated at boot, so a revocation must be delivered
  again on every boot by the trusted out-of-kernel source. A stolen key that
  was never delivered as revoked remains usable.

### 7.6 Signature and digest downgrade (D)
* *Mitigations:* algorithms have explicit identifiers; the configuration lists
  exactly which are accepted; anything else is `UnsupportedAlgorithm`; an
  accepted algorithm without a real implementation also fails closed (no weaker
  substitute); algorithm/key mismatch and wrong signature length are rejected;
  `min_security_version` rejects older images (`VersionTooOld`).
* *Residual:* rollback protection is only as good as the configured floor; no
  persistent monotonic counter exists.

### 7.6a Configuration tampering
* *Mitigations:* configuration is parsed once into an immutable value;
  contradictions and unknown bits are rejected; the default is the strictest
  shape with nothing accepted and cannot start a session.
* *Residual:* an attacker who controls the raw configuration source can choose a
  valid-but-weak configuration (for example measure-only). Measure-only never
  yields `Verified`, but a consumer that ignores `TrustState` would be misled.

### 7.7 Invalid boot handoffs (B)
* *Mitigations:* existing `BootInfo::validate` and `ValidatedBoot::validate`
  are reused; kernel range must contain the image; entry must match; memory-map
  array, framebuffer and RSDP must not overlap the kernel; overflow is an error.
* *Residual:* A1 does not verify that the map entries describing other regions
  are truthful, and does not require the kernel range to be marked reserved in
  the map (existing code reserves it itself).

### 7.8 Measurement-log abuse
* *Mitigations:* bounded, append-only, no mutable accessors; exhaustion returns
  an error and never overwrites; session pre-checks capacity so state and log
  cannot diverge; chain detects accidental alteration.
* *Residual:* an attacker with kernel-memory write access (E) can rewrite the
  log and recompute the chain. It is not tamper-proof and not attestation.

### 7.9 State-machine abuse
* *Mitigations:* private state; fixed transition table (tested exhaustively over
  all 36 pairs); `Verified` requires a genuine verified report; `Rejected` can
  never become `Verified`; recovery grants no trust and restricted recovery is
  explicit, policy-gated and logged.
* *Residual:* nothing stops other kernel code from ignoring `TrustState`.

### 7.10 Physical attacks (F)
Out of scope (§6). No software guarantee is claimed.

## 8. Summary of residual risk

| Risk | Level today | What closes it |
|---|---|---|
| No signature verification exists | Fail-closed (nothing verifies) | Approved real Ed25519/P-256 verifier + vectors |
| No trust-anchor provisioning path | Fail-closed | Verified loader/firmware that delivers the root key |
| Compromised earlier boot stage | High, unmitigated by A1 | Verified boot of the loader; verification before handoff |
| Self-verification limit | High | Move enforcement into loader/firmware |
| Revocation / rollback not persistent | Medium | Persistent counters/revocation list (later milestone) |
| Load/entry address not signed | Medium | Decide address binding policy |
| Software-only measurements | Medium | Hardware root (TPM) — not claimed |
| Unaudited in-tree SHA-256 | Low–medium | Independent review or approved library |
| Physical/DMA/memory-corruption attacks | Out of scope | Hardware and later GUARDIAN phases |
