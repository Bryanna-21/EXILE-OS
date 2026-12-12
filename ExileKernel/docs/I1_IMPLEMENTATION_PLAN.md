# I1 Implementation Plan

1. **Baseline** (done): verify `main` HEAD, read G1/G2/G3/H1/H2/H3 sources and harnesses, decide what exists vs. what is missing (`I1_BASELINE_REPORT.md`).
2. **Foundations**: `error`, `generation`, `types`, `resource_kind`, `address_range`, `validation`, `resource`.
3. **BAR path**: `bar`, `bar_decoder` over G2's decoder and G1's inventory; `device` table.
4. **Reservation core**: `reservation`, `ownership`, `resource_table`, `registry`, `statistics`.
5. **Release and verification**: `release`, `recovery`, `audit`.
6. **G-series integration**: `pci_adapter` with a G2 mirror and transactional BAR reservation.
7. **Wiring**: cfg-gated `mod i1;` in `kernel.rs`; `--i1` in `build.py`; nothing else touched.
8. **Validation assets**: `tests.rs`, `i1_common.py`, `test_i1.py`, `audit_i1.py`, `test_i1_integration.py`, `apply_i1.py`, `test_apply_i1.py`, CI workflow, manifest.
9. **Evidence**: run each check separately; record limitations; commit only the inventory; verify the remote; build and re-verify the ZIP.

## Deferred (explicitly out of scope)

BAR sizing, ROM BAR decoding, MMIO mapping, port I/O, MSI/MSI-X, DMA, bus-master control, driver start, H1 range enumeration, bridge-window validation.
