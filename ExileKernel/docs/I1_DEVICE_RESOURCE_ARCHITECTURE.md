# I1 Device Resource Architecture

I1 is a dormant, opt-in layer (`--i1`, `cfg(euk_i1)`) that tracks *reservations of device address space* (MMIO windows and I/O ports) on top of the G-series PCI foundations. Nothing in the boot path calls it.

## Layering

```
G1 pci.rs (read-only BAR bases)      G2 bar.rs (pure mask decode)      G3 policy (authorize)
          \                                  |                              |
           +--------> bar_decoder.rs <-------+                              |
                          |  BarSet / BarDescriptor                         |
                     pci_adapter.rs --------> registry.rs ------------------+
                          |  (mirror)            |  records, generations, quota
                      G2 ResourceManager     release.rs / recovery.rs / audit.rs
```

## Modules (20)

| Module | Role |
|---|---|
| `error` | One data-free `I1Error`; conversions from G2 `ResourceError` / `BarError`. |
| `generation` | Non-wrapping `Generation`; `SlotGeneration` retires a slot on exhaustion. |
| `types` | `ResourceId`, `HolderId`, `Sharing`, `ReservationState`, limits. |
| `resource_kind` | MMIO32 / below-1M / MMIO64 / I/O / ROM, with per-kind address limits. |
| `address_range` | `CheckedRange` over G2 `ResourceRange`; checked sub-range and align-up. |
| `validation` | One set of rules used by constructors *and* the audit. |
| `resource` | `ResourceDescriptor` (private fields; only validated values exist). |
| `bar` | `BarDescriptor`, `BarSet` (slot occupancy incl. 64-bit upper dword, overlap rejection). |
| `bar_decoder` | Calls G2 `decode_sized_bar`; cross-checks against G1 `inspect_function`. |
| `device` | Bounded table of described devices. |
| `reservation` | Request / record / non-clonable handle, and the conflict rule. |
| `ownership` | Holder authentication and the `RamGuard` boundary. |
| `registry` | Fixed-capacity reservation table, policy gate, two-phase release primitives. |
| `resource_table` | Per-device counters (quota, audit cross-check). |
| `release` | `release()` over a `ReleaseSink`. |
| `recovery` | Completes releases left pending. |
| `audit` | Read-only consistency audit with bounded findings. |
| `statistics` | Saturating counters and diagnostic snapshot. |
| `pci_adapter` | G1 function -> decoded, cross-checked BARs -> transactional reserve/release with a G2 mirror. |
| `mod` | Module list; `HARDWARE_ACTIVATION_PERMITTED = false`. |

## Reservation semantics

A reservation passes, in order: G3 `authorize(ReserveResource)`; descriptor revalidation; RAM guard (MMIO only); conflict scan against every live record *including pending releases*; slot availability (retired slots are skipped); per-device quota. Only then is a record written.

* Overlap is a conflict unless **both** requests opt into `Sharing::SameDevice` **and** belong to the same `DeviceId` (e.g. sub-windows of one BAR). Different devices never share; `Exclusive` never shares. Identical device+kind+range reports `Duplicate`.
* I/O and MMIO spaces never alias.
* A reservation records a validated range and nothing else. It does not permit config writes, MMIO mapping, port I/O, bus mastering, MSI/MSI-X programming, DMA or starting a driver; `g3::policy` keeps all of those denied and I1 contains no code that could perform them (the audit forbids `unsafe`, volatile access, port I/O and `bar_probe`).

## Handles and generations

`ReservationHandle` carries a registry tag, the `ResourceId` (slot + generation), the device and the holder. It is neither `Clone` nor `Copy`. Lookup checks tag, slot bounds, slot generation (and retirement), record presence, id and device. A released slot's generation advances, so old handles are `StaleHandle`; a handle from another registry is `ForeignHandle`. At `u32::MAX` the slot is retired permanently instead of wrapping.

## Release and recovery

1. `begin_release(handle, caller)` authenticates the handle and caller (`WrongCaller` otherwise, no state change) and marks the record `ReleasePending`. It is idempotent while pending.
2. `ReleaseSink::release_external` runs (for the adapter: the G2 lease release).
3. Only on success does `finish_release` drop the record, decrement the owner index and advance the generation.

If step 2 fails the record stays, still blocks conflicting requests, is reported by the audit as a pending obligation, and can be retried with the same handle or completed by `recovery::recover_pending`. Repeating a completed release returns `StaleHandle` every time. I1 never frees physical frames; it holds none.

## Ownership boundaries

* H1 remains the only physical frame inventory; H2 the only frame-ownership authority; H3 is not used (no teardown of frames occurs).
* `RamGuard` lets the kernel pass H1's usable ranges so an MMIO reservation cannot overlap RAM. `NoRamGuard` is an explicit opt-out for contexts without a RAM map.
* The G2 mirror holds one lease per exclusive I1 reservation. Shared reservations are not mirrored (G2 leases are exclusive by construction).

## Audit

`audit()` reports: invalid descriptors, duplicate records, exclusive overlaps, generation mismatches, owner inconsistencies, RAM overlap, pending releases, live-count drift and owner-index drift. Findings are bounded (16) with a total count and a truncation flag.
