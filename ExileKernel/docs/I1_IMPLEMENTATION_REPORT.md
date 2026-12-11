# I1 Implementation Report

Base: `main` @ `0eed7708552eb8480307786c9cf6715e2ab8177f`. Branch: `delivery/euk-i1-device-resource-management-2026-12-11`. The final commit id is reported with the delivery (a commit cannot contain its own id).

## Delivered

* 20 production modules in `ExileKernel/src/i1/` (about 1,700 lines) plus `tests.rs` (36 tests of the real code).
* 6 scripts (`i1_common.py`, `test_i1.py`, `audit_i1.py`, `test_i1_integration.py`, `apply_i1.py`, `test_apply_i1.py`), 5 docs, 1 CI workflow, `I1_MANIFEST.json`: 34 new files.
* 2 modified files: `src/kernel.rs` (one cfg-gated, dormant `mod i1;`) and `scripts/build.py` (`--i1`, which only sets the G3 flag and emits `euk_i1`).

## G-series integration points

| Point | Real code used |
|---|---|
| BAR arithmetic | `g2::bar::decode_sized_bar`, `validate_sized_resource` |
| Ranges / spaces / owner | `g2::resource::{ResourceRange, AddressSpace, ResourceOwner}`, `e2::device_id::DeviceId` |
| G1 inventory | `g2::bar::inspect_function` over `pci::PciFunction`; `pci::decode_bar` in tests |
| Exclusive mirror | `g2::registry::{ResourceManager, ResourceLease}` via `pci_adapter::G2Mirror` |
| Security policy | `g3::policy::authorize(Operation::ReserveResource)` on every reservation |

H1/H2/H3 are deliberately not called: PCI resources are device address space, not frames. The `RamGuard` trait is the explicit boundary for the "MMIO must not overlap RAM" rule.

## Ownership and release design

Two-phase release (authenticate and mark pending; external release; drop record and advance generation). Failures keep the record, which keeps blocking conflicts and is visible to the audit. Wrong callers and stale/foreign handles are rejected without state change. Repeat release is `StaleHandle`. Generation exhaustion retires the slot. Details: `I1_DEVICE_RESOURCE_ARCHITECTURE.md`.

## Problems found and fixed during validation

* My first `build.py` change broke `test_f3_config.py`, which asserts the exact `(a.pci or a.g2 or a.g3)` expression. The final change leaves that expression untouched (`--i1` sets `a.g3`). `test_f5.py` passes again.
* The kernel build warned about unused convenience re-exports in `i1/mod.rs`; they were removed.
* Three of my first test assertions used `Err(a).or(Err(b))`, which only ever checks `b`; they were replaced with exact expectations.

## Known limitations / deferred

* **No BAR sizing.** G1 reports bases only, and sizing needs config writes. I1 consumes sizing masks from a separately authorized probe and cross-checks them against G1; unsized BARs are never reservable.
* **No ROM BAR decoding**; `ExpansionRom` is descriptor-only.
* **No H1 range enumeration exists**, so the RAM guard is caller-supplied; the kernel does not yet wire H1's ranges into it, and nothing in the boot path calls I1.
* **Bridge windows** (forwarding ranges of PCI-PCI bridges) are not validated.
* **Shared reservations are not mirrored** into G2 (leases are exclusive).
* `--i1` implies `--g3`, so an `--i1` image performs the same read-only G1 discovery that `--g3` already does at boot; I1 itself runs nothing.
* The registry is a plain value without internal locking; callers serialize access.
* Bare-metal, Multiboot, QEMU and CI results are not claimed; see `I1_VALIDATION.md`.
