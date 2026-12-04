# G5 dependencies and ordering

| Dependency | Existing owner | G5 use | Required condition |
|---|---|---|---|
| Process identity and lifecycle | D5 `process.rs` | `owner_context`, `ProcessPolicyTable` | Resolve current thread to a live process in kernel code. |
| User virtual address bounds | D5 `usermode.rs` | `user_range` | Preserve D5's user-half constants and overflow policy. |
| User page permission and copy | D5 `UserMemory` / address space | `copy_user`, `user_string` | Bind memory backend to the calling process's address space. |
| Saved user return frame | D5 `usermode.rs` | `return_validation`, `return_path` | Keep D5 as the only architectural return validator. |
| D5 syscall ABI | D5 `usermode.rs` | `numbers`, `integration` | Do not renumber calls 0–4. |
| B3 IPC ABI and blocking dispatch | B3/B4 | `integration`, `ipc_policy` | Route 0x40–0x48 to B3 after G5 policy preflight. |
| Capabilities and handles | D6 (and B3 for its own IPC path) | `capability_owner`, `handle_access`, `capability_transfer` | Resolver must check caller ownership and rights against the existing table. |
| Scheduler/thread state | D5/D3/C5 | `owner_context`, entry integration | Current thread must be running; no user-supplied owner. |
| Build/test | `scripts/build.py`, `scripts/test.py` | `--g5`, `test_g5.py`, `audit_g5.py` | Explicit opt-in; default build remains unchanged. |

## Ordering

1. Initialize D5 scheduler, process table and process address spaces.
2. Initialize the selected existing IPC/capability backend.
3. Resolve a trusted process identity for each user process.
4. Insert a default-deny policy; allow only the intended syscall numbers.
5. Register G5 extension handlers once; seal the registry and per-process policy before user entry.
6. For every syscall, validate the saved frame, resolve caller identity, apply policy, route to D5/G5/B3, then use D5 return validation and result handling.
7. On exit, complete D5 process teardown and B3/D6 cleanup before removing the G5 policy record.

The `--g5` build flag only compiles the overlay with existing D5/G4/D6 dependencies. It is not a boot-time activation switch.
