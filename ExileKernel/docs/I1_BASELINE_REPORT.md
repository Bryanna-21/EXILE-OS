# I1 Baseline Report

Base: public `main` at `0eed7708552eb8480307786c9cf6715e2ab8177f` (verified, clean worktree).
Branch: `delivery/euk-i1-device-resource-management-2026-12-11`.

## What already exists (inspected, not assumed)

| Area | Real code | What it gives I1 |
|---|---|---|
| G1 PCI discovery | `src/pci.rs`, `Meta/Exile/platform/src/hal/pci.rs`, `src/e2/*` | `PciFunction.bars: [Option<BarInfo>; 6]` (base, kind, prefetchable; **no size**), `decode_bar`, `DeviceId` (bus-qualified, non-zero generation). Config access is read-only mechanism #1 / ECAM helpers. |
| G2 resources | `src/g2/{resource,registry,bar,bar_probe}.rs` | `ResourceRange` (half-open, per-space limits), pure `decode_sized_bar`, `inspect_function`, exclusive generation-checked `ResourceManager<N>`. `bar_probe` is a gated, **writing** probe that needs an unsafe quiescence token. |
| G3 policy | `src/g3/policy.rs` | `authorize(Operation)`: only metadata operations allowed; `WriteConfig`, `EnableBusMaster`, `MapMmio`, `PortIo`, `ProgramMsi`, `StartDriver`, `SubmitDma` are denied. |
| H1 | `src/frame_alloc.rs` | Sole physical frame inventory. No public enumeration of all managed ranges. |
| H2 | `src/h2/*` | Bounded ownership ledger / leases over H1 tokens. |
| H3 | `src/h3/*` | Reclamation over H2. |
| Build / CI | `scripts/build.py`, `.github/workflows/euk-*.yml` | cfg-gated opt-in modules (`euk_pci`, `euk_g2`, `euk_g3`, ...). |

## What is genuinely missing (what I1 adds)

* A typed resource model that is richer than `ResourceRange`: kinds (32-bit, below-1M, 64-bit MMIO, I/O port, ROM), alignment, prefetch, BAR index, checked descriptors.
* A **sharing contract** (G2 leases are exclusive only) and per-device quotas.
* A **release protocol**: G2's `release` is one atomic step; there is no pending state, no caller authentication and no recovery after a partial failure.
* Generation **retirement** (G2 returns an error on exhaustion but never retires a slot).
* A bounded **audit** and statistics for reservations.
* The G1 -> G2 **bridge**: G1 knows bases without sizes, G2 decodes sizes without knowing G1's function; nothing cross-checks the two.
* An explicit **RAM boundary** between device address space and H1-managed memory.

## What I1 does not build (and why)

* No second PCI scanner or BAR decoder: `decode_sized_bar` and `inspect_function` are called.
* No allocator and no frame ownership: PCI resources are device address space, not CPU physical frames. I1 never creates, borrows or fabricates an H2 handle, and never calls H1/H2/H3. `ownership::RamGuard` is the narrow explicit boundary through which the kernel can pass H1's usable ranges.
* No BAR sizing. Sizing needs config writes; `bar_probe` is deliberately not used. I1 accepts sizing masks produced by a separately authorized probe and cross-checks them against G1's read-only inventory.
* ROM BAR decoding (needs a config write); `ResourceKind::ExpansionRom` exists for caller-built descriptors only.

## Protected files

Every file under `ExileKernel/src` except `src/i1/` and `src/kernel.rs`, `Meta/Exile/platform/src/hal/pci.rs`, and every pre-existing script except `scripts/build.py` are hashed (SHA-256, LF-normalized) in `I1_MANIFEST.json`. The two permitted edits are `src/kernel.rs` (one cfg-gated `mod i1;`) and `scripts/build.py` (`--i1`). `audit_i1.py` also diffs the tree against the base commit when git history is available.

## Conflicts with the expected architecture

None that block implementation. Two limitations are documented rather than hidden: G1 provides no BAR sizes, and H1 offers no range enumeration, so the RAM guard is caller-supplied.
