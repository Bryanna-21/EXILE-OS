# Rollback / failure-injection test matrix (Mission F2)

Run by `scripts/test.py` (Mission F section; the script also fails if any F2 module lists
zero tests). Every test asserts mapping count, `TableStore` live count, backend
registration count, frame-source ownership, entry contents, store-pending leases, the VM
ledger and health. `tests/mod.rs::assert_clean` is the shared "verified clean" check.

| Required case | Test(s) |
|---|---|
| frame allocation failure | `table_store::frame_allocation_failure_*`, `map::frame_allocation_failure_at_each_table_level_*`, `huge_page::map_2m_allocation_*`, `huge_page::split_failure_stages_*` |
| lease validation failure | `table_store::failed_lease_validation_*`, `map::lease_validation_failure_*`, `huge_page::*` |
| table zeroing failure | `table_store::zeroing_failure_*`, `map::table_zeroing_failure_*` |
| ownership registration failure | `table_store::registration_capacity_*`, `stale_or_mismatched_lease_*`, `map::ownership_registration_exhaustion_*`, `hardware::owned_registration_*` |
| parent-table allocation failure | `map::frame_allocation_failure_at_each_table_level_*` |
| intermediate mapping (parent/leaf write) failure | `map::parent_and_leaf_write_failures_*`, `huge_page::map_2m_construction_failure_*` |
| mapping rollback failure | `map::rollback_write_failure_poisons_*`, `huge_page::map_2m_rollback_failure_*` |
| huge-page split failure | `huge_page::split_failure_stages_*`, `split_flush_failure_*`, `split_cleanup_failure_*` |
| malformed huge-page parent | `huge_page::malformed_parent_entries_take_the_abort_path`, `map::malformed_parent_*` |
| detached-table release failure | `unmap::detached_table_release_failure_*`, `detached_table_backend_release_failure_*`, `huge_page::unmap_2m_release_failure_*` |
| failure detaching each parent link | `unmap::failure_pruning_each_parent_link_*`, `huge_page::unmap_2m_failure_detaching_*` |
| invalidation failure (page / after all links detached) | `unmap::page_invalidation_failure_*`, `invalidation_failure_after_all_links_detached_*`, `huge_page::unmap_2m_invalidation_*`, `map::leaf_invalidation_failure_*` |
| hardware backend registration/release failure | `hardware::*` |
| cleanup retry failure, then success; repeats/idempotency | `map::repeated_cleanup_failures_*`, `unmap::cleanup_retry_failure_then_success_*`, every `recover()` repeated in the poison tests |
| poisoned-state rejection | `map::rollback_write_failure_*`, `unmap::restore_failure_poisons_*`, `unmap::poisoned_vm_refuses_teardown_*` |
| boot self-test honesty | `boot_selftest::*` |

Fault injection: `MockFrames::{fail_allocations, reject_validations, fail_next_releases}`,
`MockBackend::{fail_zeroes, fail_writes, fail_releases, clear_failures}`, `MockTlb`
(`fail`, and `len = 63` to fail only the full flush after a page invalidation).

Not covered: SMP shootdown (not implemented), real hardware/QEMU (not run).
