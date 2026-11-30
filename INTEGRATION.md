# Mission F integration status

Mission F is wired into `ExileKernel/src/e3/vm/mod.rs` through `pub mod mission_f;`.
Its hardware backend uses the ownership-aware `PageTableMemory::zero_table_owned`
contract already exposed by the baseline VM:

- `TableStore::allocate` validates the `FrameLease` immediately before registration.
- The backend checks `lease.physical() == physical`.
- The hardware backend rejects raw `zero_table` registration.
- It zeroes all 512 entries before publishing the frame in its registration ledger.

`PageTableVm::new` remains an inactive-root constructor. Mission F does not write CR3,
activate a new root, execute INVLPG, or implement remote SMP TLB shootdown.

`DeferredTlb` records invalidation obligations only. It is not a `TlbInvalidator`
and must not be treated as evidence that hardware invalidation has completed.

The `MappedWindowBackend` is unsafe to construct unless the supplied physical window
is permanently mapped, writable, correctly aligned, and remains valid for the
backend's lifetime. The caller must also ensure the frame allocator and page-table
ownership policy agree about the supplied physical range.

## Validation boundary

The source bundle's static checker verifies required files and forbidden CR3 activation
tokens only. It does not compile Rust, execute the VM tests, validate a real direct map,
or establish hardware correctness. Run the commands in `ExileKernel/VALIDATION.md`
with the pinned Rust 1.91.1 toolchain before integration or release.
