# J2 implementation report

J2 accepts only I1 `DeviceTable`, reuses J1's generation-qualified lease (including its registry tag), and preserves each complete G3 `VectorLease` owner/generation. It does not allocate vectors. The J1 snapshot/obligation extension prevents `begin_release` while any J2 registration obligation exists. J2 delegates publication and removal to the existing `IrqTable` and leaves dispatch entirely with the existing IRQ path; there is no second dispatch implementation.

Multi-vector registration is sequential. If a later vector fails, J2 attempts reverse-order deregistration. A fully successful rollback clears the J1 obligation; any failed deregistration retains the exact vector bit and a recoverable J2 record. In that case `bind` returns a handle whose state is `RecoveryRequired`; it does not report a fully bound registration. Normal unregistration uses the same retryable cleanup.

The host suite contains 22 named J2 unit cases, including real `IrqTable` in-flight removal and deterministic mock rollback failure. This delivery is source-level implementation. Rust compilation, host tests, no_std build, kernel builds, QEMU and physical hardware validation must be run in the repository CI/toolchain environment; no unexecuted result is marked passed.
