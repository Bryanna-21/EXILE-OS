# Required TableStore/backend contract

The current baseline `PageTableMemory` exposes only `zero_table(physical)`. The Mission F hardware backend intentionally refuses to pretend that a raw physical address proves ownership.

Required trait extension shape:

```rust
fn zero_table_owned(
    &mut self,
    physical: u64,
    lease: FrameLease,
) -> Result<(), BackendError> {
    if lease.physical() != physical {
        return Err(BackendError::Ownership);
    }
    self.zero_table(physical)
}
```

`TableStore::allocate` must first call `self.frames.validate(frame)`, then call `zero_table_owned(frame.physical(), frame)`. The hardware implementation must override this method, zero the full table, and publish the registration only after zeroing succeeds. Its raw `zero_table` implementation must reject registration. Update `BackendError` with a distinct ownership/registration error and test stale-lease rejection, duplicate registration, capacity, bounds, and zero-before-publish.
