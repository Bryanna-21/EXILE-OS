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

## F5: frames from H2 (`e3::vm::h2_frame_source`)

`H2FrameSource` implements `FrameSource` over an `H2Memory`, so a `PageTableVm` (and an F4
`AddressSpace`) can draw every table and data frame from H2 ownership instead of straight from
the H1 allocator. Rules:

* One H2 allocation (one page, one configured `FrameOwner`) per frame; the source holds the only
  `H2FrameHandle`. A `FrameLease` is a generation-checked name for it, never release authority.
* `release` hands the handle back to H2 first; if H2 refuses, the slot keeps the handle and the
  lease stays valid for a retry. A slot whose generation is exhausted is retired.
* `validate` also requires H2 to still report the frame as live and owned by the configured owner.
* Leases carry no instance identity (true of every `FrameSource`); distinct sources over distinct
  allocators are told apart by ownership state and physical address only.
* Dropping the source with live leases abandons their handles; release everything or tear the VM
  down first. The type is opt-in, never constructed on the boot path, and never touches CR3.
