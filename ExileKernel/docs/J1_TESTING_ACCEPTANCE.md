# J1 Testing and Acceptance

The Rust tests cover MSI count rules, MSI-X count bounds, unknown devices, vector-pool
exhaustion rollback, device/holder binding, foreign and stale handles, mismatched holder-label rejection, audit consistency,
and explicit recovery behavior.

`test_j1.py` compiles and executes production-source host tests and performs a
warnings-denied no_std metadata compile. `test_j1_integration.py` builds both the
default and explicit `--j1` kernel configurations. I1 host and integration regressions
remain required. QEMU and physical hardware tests are separate evidence categories.
