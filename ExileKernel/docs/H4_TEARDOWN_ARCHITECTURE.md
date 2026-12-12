# EUK H4 — Production teardown architecture

## Scope

H4 coordinates teardown of E3 page-table resources with the existing H3 Reclaimer. H1 remains the sole physical allocator; H2 remains the sole ownership authority; H3 remains the sole reclamation engine. H4 owns transaction progress and subsystem lifecycle metadata only.

H4 is opt-in (build.py --h4 / euk_h4) and is not called by the default boot path. No CR3 activation, TLB shootdown, SMP reclamation, pressure worker or H5 policy is introduced.

## Ownership path

E3 PageTableVm → TableStore backend detach → consume H2FrameSource → H2FrameHandoff → H4Session → existing H3 Reclaimer → H2Memory::release → H1 allocator only when H2's final reference and pin rules permit it.

The H2 handoff carries the original non-cloneable handles. It does not recreate handles from physical addresses or from FrameLease metadata.

## Lifecycle

The E3 consuming API first verifies that the VM is active, healthy, unmapped, has no tracked data frames and has no unresolved cleanup obligations. It flushes the local TLB before backend table registrations are detached. TableStore records each successful detach as BackendReleased; an error returns the complete VM with the partial progress retained.

After all backend registrations are detached, the source preflight checks that the table-store leases exactly cover the source's live slots, are unique and generation-current, and that each H2 handle validates against the original H2Memory instance with one reference and zero pins. Only then is the source consumed.

The returned H2FrameHandoff owns the original mutable H2Memory borrow and the original H2FrameHandle values. H4 validates the batch again before constructing H3's Reclaimer. This ends the source borrow before H3 takes its own mutable reborrow.

## Physical release semantics

H3 outcomes count H2 leases relinquished. H4 deliberately does not claim that H1 returned physical pages merely because H3 registration or a logical transition succeeded. The H2 release implementation determines whether the physical allocation can be returned after references and pins are considered.
