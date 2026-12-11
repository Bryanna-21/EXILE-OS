# J1 Architecture — Device-Bound Interrupt Resource Leases

G3 already provides a bounded abstract vector pool and permits `PlanInterrupt`.
I1 establishes generation-qualified device identity, but no layer ties a device
identity to a holder-authenticated multi-vector allocation lifecycle. The IRQ table
separately owns live handler publication and dispatch. J1 fills this bounded gap.

J1 verifies a device through I1 `DeviceTable`, authorizes planning through G3 policy,
and leases vectors from G3's existing `VectorPool`. Its own fixed-capacity table records
the device/holder association, generation, requested mode/count, and outstanding G3
leases. J1 owns no second vector allocator.

Allocation is transactional. Partial allocations are released; if rollback fails,
the record remains `RecoveryPending`. Release is two phase and requires the
non-clonable handle plus a matching caller-supplied holder label. `HolderId` is a
namespace label, not proof of an authenticated principal; handle possession is the
capability boundary. A successfully released lease is removed from the record; a
failed lease remains available for retry. Slot generations never wrap.

All registry operations require `&mut self`; this serializes access through Rust's
exclusive-borrow rules. J1 does not claim interrupt safety, lock-free operation, or
SMP-safe concurrent mutation. The existing IRQ table remains responsible for handler
registration and dispatch.

J1 does not program MSI/MSI-X, touch controller registers, install handlers, map MMIO,
perform port I/O, enable bus mastering, submit DMA, or start drivers.
