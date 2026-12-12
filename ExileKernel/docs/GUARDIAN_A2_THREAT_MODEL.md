# GUARDIAN A2 — Threat Model

## Assets

* Integrity of registered kernel regions (text, read-only data, data,
  descriptor tables, page tables) after boot.
* The trust decision derived from A1.
* The audit trail (journal) of integrity events.

## In scope: what A2 detects or prevents

| Threat | Mechanism | Result |
|---|---|---|
| Region content modified after baseline | measurement mismatch | `Compromised`, `Critical` event, access denied |
| Content "put back" after a compromise | `Compromised` has no path to `Trusted` | stays `Compromised` |
| Silent baseline replacement | compare-and-swap ticket, lifecycle and trust-state gates, exact-value commit | `BaselineStale` / `UpdateNotPermitted`; denial journaled |
| Writable+executable mapping | `Permissions` cannot represent W^X; `observe_permissions` flags raw W^X | `Compromised` |
| Permission drift versus registration | `observe_permissions` | `Compromised` |
| Overlapping or duplicate registrations | registry checks | rejected |
| Late registration after activation | registry sealed on `activate` | `RegistrySealed` |
| Forged A1 handoff evidence | private `A1Evidence` fields; production extraction from `BootTrustSession`; matching image identity for Verified digest | no production constructor; validation refuses missing/mismatched evidence |
| Premature trust (before A1 result) | dormant gate; `Grant` only from `validate_evidence` | `NotActivated` |
| Trust despite failed or unverified boot | handoff rejects every A1 state except `Verified` (and opt-in `Restricted`) | rejected; `Restricted` capped at `Degraded` |
| Unreadable or lying memory view | wrong length or unreadable is an error | `Degraded`, never a match |
| Journal flooding to hide a violation | unread `Critical` events are never overwritten; refusal sets fault | `JournalFull`, fail-closed in `Enforce` |
| Policy relaxation to escape enforcement | relaxing refused while any region is `Compromised` | `PolicyChangeDenied` |
| Integer overflow in addresses, lengths, counters | checked arithmetic, bounded sizes | error, never wrap |
| Timing leak when comparing digests | A1 constant-time comparison | n/a |

## Out of scope: what A2 does NOT defend against

1. **A compromised earlier boot stage or a compromised kernel.** A2 runs inside
   the kernel it monitors. An attacker who already controls kernel code can
   alter A2 itself, its baselines or its journal. A2 detects tampering by
   *less privileged* actors and by accident; it is not a root of trust.
2. **Caller authentication.** The kernel has no privilege separation that A2
   can use, so `authorize_update` cannot prove who is calling. The
   compare-and-swap, lifecycle and state gates stop accidental and blind
   replacement, not a caller that knows the current baseline and can call A2.
3. **Hardware enforcement.** A2 does not program page tables, the MMU, IOMMU or
   any hardware memory protection. `observe_permissions` trusts the bits the
   caller supplies.
4. **Time-of-check to time-of-use.** A region can change between two
   measurements. A2 detects the change at the next measurement; it does not
   prevent it, and it does not measure continuously.
5. **DMA and other bus masters, physical attacks, firmware and SMM.**
6. **Production memory access.** A2 ships only a host test adapter; there is no
   production `MemoryView` and no `unsafe` physical-memory reader.
7. **A1 limits that flow through.** The production A1 has no signature
   implementation, no provisioning path and no Secure Boot or TPM integration,
   so it cannot reach `Verified` today. A2's `Verified` acceptance path is
   exercised only on constructed evidence (a pure function); real-session tests
   cover the rejection paths and the real measure-only `Restricted` path.
8. **Measurement chain head is not content equality.** The grant records A1's
   chain head. It does not prove the in-memory regions equal the verified
   image file.
9. **Journal persistence.** The journal lives in memory; it is lost on reset
   and is not tamper-evident against a kernel-level attacker.
10. **Side channels** beyond constant-time digest comparison.

## Fail-closed summary

Unknown, unreadable, mismatched, unregistered, over-capacity, or inconsistent
input always results in an error or a denial, never in trust.
