# J2 architecture — handler binding lifecycle

J2 is a bounded lifecycle adapter between J1's device-bound lease and the existing `crate::irq::IrqTable`. It does not allocate vectors, dispatch interrupts, program controllers, or create a competing IRQ handler registry. Its `BindingRegistry` is bounded lifecycle metadata only.

J1 gains one narrow contract: a lease may hold one handler-binding obligation. The IRQ owner id is derived from the J1 `HolderId` namespace label; this is not principal authentication, and possession of the non-clonable handles remains the software capability boundary. `claim_handler_binding` validates the generation-qualified J1 handle and I1 device authority, returns an immutable snapshot containing the complete G3 `VectorLease` identities (vector, owner and generation), and blocks J1 release. J2 preserves those vector generations in each binding record rather than reducing the association to a bare vector number. J2 clears that obligation only after every IRQ-table registration has been synchronously deregistered.

The existing IRQ table is authoritative. `register` publishes a handler and `deregister` first closes dispatch admission, unpublishes the handler, then waits up to its bounded spin limit for in-flight dispatch. `Ok` means the IRQ owner/cookie are released after the table’s bounded in-flight counter wait. `Busy` means the handler is unpublished but the vector owner claim remains; J2 retains the vector bit, cookie metadata and J1 obligation for retry. The repository interrupt documentation explicitly limits its broader SMP claims; J2 does not add cross-CPU synchronization or claim that hardware delivery has been validated.

The audit compares every vector in each retained J1 lease with the IRQ table: a tracked bit without the expected owner is missing, while an expected owner on an untracked vector is an orphaned registration. It does not attempt to attribute unrelated IRQ owners outside the J1 lease set.

All J2 registry mutation uses `&mut self`. This serializes the metadata operations; it does not create a new lock, worker, or SMP scheduling contract.


`Unbound` is represented by the absence of a J2 record; `Released` is represented by retiring the slot generation after cleanup. There is no separate disable-pending state because the inspected IRQ API exposes no independent disable operation: `deregister` closes dispatch admission and removes publication as one operation. J2 does not release the J1 vector lease; after J2 clears its handler obligation, the lease holder may separately invoke J1's release protocol.
