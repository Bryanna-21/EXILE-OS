# G3 validation record

## GitHub baseline verification

- Repository: `Bryanna-21/EXILE-OS`
- Inspected baseline: `ab34fb641113eb456867779eb1d0acaea1ad18e4`
- Target branch: `euk/mission-g3-pci-capability-driver-binding`
- Target branch head at initial inspection: `ab34fb641113eb456867779eb1d0acaea1ad18e4`
- G2 commit in the inspected history: `d124033ffd5c24710914ed7eeee9172032f207a0`
- The inspected baseline contained no G3 source or package files.

## Source corrections and integration

- Added header-type-aware standard capability pointer handling, including CardBus.
- Preserved repeated vendor-specific capabilities while detecting pointer cycles.
- Made MSI and MSI-X decoders verify capability IDs.
- Added MSI capability structure-length bounds checking.
- Validated MSI-X BAR identity, memory-space type, resource sizing, in-BAR bounds and table/PBA non-overlap.
- Added structured PCI identity to scan results and required driver descriptor matching before metadata binding.
- Completed the lifecycle transition to `Bound` and guarded release transitions.
- Preserved reverse-order resource release and retryable remaining leases.
- Hardened the host config-space mock against invalid BDF indices.
- Added an opt-in `--g3` build path, host tests, static audit and QEMU boot regression.
- The installer preflights integration anchors and enforces the exact 20-module source inventory.

## Validation performed

### Package and scripts

- All entries in `SHA256SUMS.txt` verified successfully.
- Python syntax compilation passed for the installer and integration/test scripts.
- Installer fixture application and idempotency checks passed.
- `git diff --check` and staged whitespace checks passed.

### Rust and static checks

- Pinned compiler: Rust `1.91.1`.
- Target: `x86_64-unknown-none`.
- G3 host tests: 13 passed, 0 failed.
- G3 `no_std` metadata compile check passed.
- G3 static boundary audit passed: exactly 20 expected Rust modules, no `unsafe` tokens or hardware access primitives, and explicit activation-denial policy.
- G3 kernel build completed and linked `euk.elf`.
- ELF64, Multiboot, entry-point and static-linkage checks passed.
- The G3 kernel build emitted 15 compiler warnings; it completed without errors.

### Integrated host test groups

The integrated test runner reported:

- C5: 363 passed, 0 failed.
- Mission F: 159 passed, 0 failed.
- G1: 35 passed, 0 failed.
- G2: 9 passed, 0 failed.
- G3: 13 passed, 0 failed.

These are the reported group totals; they do not imply that every QEMU stage in the full boot suite completed.

### G3 QEMU runtime check

A dedicated QEMU q35 G3 build-and-boot check passed:

- G3 kernel compiled for `x86_64-unknown-none` with the pinned compiler.
- GRUB ISO creation and kernel ELF checks passed.
- QEMU q35 reached `EUK BOOT_OK`.
- PCI discovery reported 6 functions discovered and registered.
- QEMU returned the expected test exit code 33.
- The log reported `drivers_started=0`, `bus_master=0`, `BAR_sizing=disabled` and `ECAM=disabled`.

This validates the G3 PCI discovery and registration path under the tested QEMU q35 configuration. It does not validate physical hardware or device-driver activation.

## Incomplete and unperformed validation

- The complete `boot_test.py` suite did not finish. Its Mission F VM-selftest stage failed to compile because the existing kernel hook declares `mod vm_selftest`, but `ExileKernel/src/vm_selftest.rs` is absent from the inspected repository. The G3 q35 test was therefore run independently.
- Physical hardware testing was not performed.
- No PCI device driver was started or activated.
- BAR sizing, ECAM access, MSI/MSI-X activation, DMA and real hardware resource assignment were not tested.

## Release assessment

G3 has passed its host tests, `no_std` metadata check, static boundary audit, pinned target build, ELF checks and dedicated QEMU q35 discovery/registration boot test.

The full integrated boot suite remains incomplete because of the separate Mission F missing-module blocker. G3 is **QEMU-tested for PCI discovery and registration**, not hardware-validated and not driver-activation validated. Do not claim physical-device support or runtime validation of untested functionality.
