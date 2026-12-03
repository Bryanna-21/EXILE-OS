# EUK Mission G3 — PCI capability discovery and metadata driver binding

## Verified repository baseline

- Repository: `Bryanna-21/EXILE-OS`
- GitHub `main` commit inspected: `ab34fb641113eb456867779eb1d0acaea1ad18e4`
- Integrated G2 commit in that history: `d124033ffd5c24710914ed7eeee9172032f207a0`
- Target branch: `euk/mission-g3-pci-capability-driver-binding`
- The target branch existed at the inspected baseline commit when this package was checked.

This is a source overlay for that repository snapshot. Re-check the target branch and current `main` before applying if either has moved.

## Scope

G3 adds:

- Validated PCI BDF identity and read-only configuration access through G1's checked mechanism-1 adapter.
- Standard capability-list traversal with header-type-aware pointer selection, bounds checks and cycle detection.
- Metadata-only MSI and MSI-X decoders.
- MSI-X table/PBA geometry validation against sized G2 memory BARs, including overlap rejection.
- Read-only endpoint identity snapshots and deterministic PCI-ID matching.
- Fixed-capacity driver metadata registration.
- Generation-checked software interrupt-vector reservations.
- Transactional G2 resource-lease reservation and retryable release.
- An explicit policy boundary denying configuration writes, MMIO mapping, port I/O, MSI programming, DMA submission, bus mastering and driver startup.

## Safety boundary

G3 does not start drivers or execute callbacks. It does not write PCI configuration space, probe BARs, map MMIO, perform port I/O, program MSI/MSI-X, submit DMA, or enable bus mastering. The interrupt-vector pool reserves software metadata only; it does not configure an interrupt controller or deliver hardware interrupts.

The G3 module is compiled only by the explicit `build.py --g3` option. It is not called during the normal boot path. A QEMU boot regression can demonstrate that the opt-in build still boots normally; it does not demonstrate device operation.

## Install

1. Start from the G3 target branch and confirm the repository baseline is compatible with the commit above.
2. Extract this ZIP into the repository root, preserving the directory structure.
3. Run `python apply_g3.py` from the repository root. The installer checks the complete 20-module inventory and validates every integration anchor before changing any existing file.
4. Review the four modified existing files: `ExileKernel/src/kernel.rs`, `ExileKernel/scripts/build.py`, `ExileKernel/scripts/test.py`, and `ExileKernel/scripts/boot_test.py`.
5. Use the pinned Rust 1.91.1 toolchain and normal `x86_64-unknown-none` sysroot:
   `python ExileKernel/scripts/build.py --g3 --output ExileKernel/build/g3`
6. Run:
   - `python ExileKernel/scripts/test_g3.py`
   - `python ExileKernel/scripts/audit_g3.py`
   - `python ExileKernel/scripts/test.py`
   - `python ExileKernel/scripts/boot_test.py`

The installer is idempotent for a fully applied overlay and refuses partial or ambiguous integration anchors. It does not commit, push, merge, or alter Git references.

## Delivery contents

The package contains 20 Rust G3 modules, two G3 validation scripts, three mission documents and the installer. The 20-module count is a source inventory, not a substitute for tests or runtime evidence.

See `G3-MANIFEST.txt` and `G3-VALIDATION.md` for file accounting and evidence status.
