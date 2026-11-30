# Deferred invalidation

`DeferredTlb` records page invalidations in a bounded array, coalesces duplicates, and escalates overflow to a full-flush requirement. It is not a hardware TLB invalidator and does not implement `TlbInvalidator`.

The record may only be acknowledged after a separate protocol actually completes the required invalidation. Mission F does not define or invoke that protocol.
