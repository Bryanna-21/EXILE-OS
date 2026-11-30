# Mission F ownership and lifetime

Every page-table frame is represented by a `FrameLease` held by `TableStore`.
Before hardware registration, `TableStore` validates that lease with its
`FrameSource`; the backend then verifies that the lease's physical address matches
the requested address.

The hardware backend accepts only `zero_table_owned`. It zeroes the entire table
before publishing the registration. Raw-address `zero_table` is rejected.

A table may be reclaimed only after all parent links that can reach it are detached
and the required TLB invalidation has completed. If either condition is uncertain,
the VM must retain the lease and reject further mutation. `TableStore` retains failed
frame releases for later cleanup.

The mapped physical window is an unsafe caller-supplied invariant: it must describe
a writable, permanently mapped, page-aligned virtual range corresponding to the
physical range, and it must outlive the backend.
