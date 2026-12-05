# H2 delivery notes

This ZIP is an overlay for the exact `main` baseline recorded in `H2_PHYSICAL_MEMORY.md`. It does not include or replace the full repository.

1. Extract at the repository root, preserving `ExileKernel/` paths.
2. Run `python3 ExileKernel/scripts/apply_h2.py` to apply the two exact integration edits. The script is idempotent and refuses ambiguous anchors.
3. Run `python3 ExileKernel/scripts/audit_h2.py` and `python3 ExileKernel/scripts/test_apply_h2.py`.
4. With the pinned Rust 1.91.1 host compiler, run `EUK_HOST_RUSTC=/path/to/rustc python3 ExileKernel/scripts/test_h2.py`.
5. Run the existing full test harness and production build from `ExileKernel/`.

No GitHub writes were made. The patch does not alter Serenity, `Kernel/`, Cargo configuration, or the default boot path beyond adding a bounded H2 allocate/release self-check after the already-existing H1 handoff.
