
# J3 baseline reconnaissance

Repository: `Bryanna-21/EXILE-OS`

Verified latest `main` baseline: `41f3e5d72410ff125b400ba347de4e73333696f5`, the merge commit for J2 PR #116. J2 PR #116 head was `b4a91a69cd5288b9a5954347751fe2b3d21bb265`, merged into `main`. J1 PR #115 was previously merged; J2's manifest records its dependency merge as `a34926b4ea4c7e4177184e71d9879b40a363df82`.

Inspected J2 APIs: `BindingRegistry::state`, `vectors`, `audit`; `BindingHandle::id`; J2's existing IRQ adapter; J1's generation-qualified lease snapshot. Inspected `irq.rs`: `IrqTable::owner_of`, `in_flight`, `register`, `deregister`, and free function `irq::dispatch`. J3 records `irq::Outcome` from the authoritative IRQ entry/dispatch path. It does not call `irq::dispatch` itself because that would invoke a handler outside the documented interrupt context. The existing IRQ table remains the sole handler lookup and in-flight authority.

Minimal predecessor API addition: `BindingHandle::registry_tag()` exposes the already-stored J2 registry tag so J3 can bind a delivery identity to the exact J2 registry. It does not change J2 lifecycle semantics.

The J2 branch manifest predates the final merge commit and contains its earlier baseline; J3 uses the actual current-main merge commit above rather than inheriting that stale baseline.
