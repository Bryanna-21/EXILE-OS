# Transactional rollback requirements

For any operation that creates intermediate page tables:

1. Record each new parent/index/token triple.
2. Attempt to detach every newly-created parent link before reclaiming any frame.
3. If any detach fails, retain all potentially reachable frames and poison the VM.
4. If detachment succeeds, complete the invalidation protocol appropriate to the
   root's activation state before releasing any frame.
5. If invalidation fails, retain the frames and poison the VM.
6. Only after successful detachment and invalidation may frame leases and backend
   registrations be released.
7. A failed reclamation must remain represented in `TableStore` for retry; mutation
   must not continue as though cleanup succeeded.

`huge_page.rs::fail_huge` now follows the detach-all, invalidate-all, then release
ordering. The split rollback path restores the old huge entry and attempts a full
invalidation independently; if either step fails, it retains the new table and
poisons the VM.

The current `TlbInvalidator` contract is local to the executing CPU. It does not
provide remote SMP shootdown. This VM must not be used concurrently on multiple
CPUs without a separately audited shootdown and address-space synchronization
protocol.
