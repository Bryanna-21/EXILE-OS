# J1 Integration

I1 is already merged into current `main` (PR #114). J1 consumes the existing
`ExileKernel/src/i1/device.rs` `DeviceTable` and E2 `DeviceId`; it does not import,
replace, or rebase I1 files.

J1 is declared under `#[cfg(euk_j1)]`. `build.py --j1` implies `--i1`, which in turn
enables the existing G3/G2/G1 metadata foundations. The default build emits neither
`euk_i1` nor `euk_j1`; no boot-path call is added.

J1 checks I1's `DeviceTable` for the exact E2 `DeviceId`. Device removal must wait
until `InterruptRegistry::active_for_device` returns zero, including pending release
records. J1 only leases vector numbers; handler registration and dispatch remain the
existing IRQ subsystem's responsibility.
