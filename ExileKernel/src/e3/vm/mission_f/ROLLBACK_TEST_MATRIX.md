# Required rollback test matrix

The complete E3 VM host test target must cover:
- failure allocating each intermediate table level;
- backend zero/register failure and failed lease release;
- parent-entry write failure at every created level;
- leaf-entry write failure;
- page invalidation failure and rollback invalidation failure;
- huge-page construction failure after each parent link;
- failure detaching each parent link;
- invalidation failure after all links detached;
- frame release failure after invalidation, with ownership ledger retained;
- retry cleanup and poisoned-state rejection.

For each case assert mapping count, TableStore live count, backend registration count, lease validity, parent entry contents, pending cleanup count, and poison state.
