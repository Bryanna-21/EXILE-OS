# Bounded inactive-root self-test

The self-test helper accepts closures for map, translate, unmap, and deferred invalidation. It verifies a single aligned borrowed page and confirms the invalidation is recorded. It does not access CR3, invoke hardware invalidation, or prove hardware behavior.

The caller must guarantee the VM object is inactive and the physical test page is reserved and safe to borrow. Use a dedicated test VA that cannot collide with existing mappings.
