# G5 test results

| Validation | Result | Evidence / limitation |
|---|---|---|
| Repository base and G4 merge | PASS | `main` at `d8a0a587dadc6faec9ebc65480ab160c858e7442`; merge PR #63. |
| G5 static source audit | PASS | `ExileKernel/scripts/audit_g5.py`. |
| Python syntax for G5 scripts | PASS | `ast.parse` inside the static audit. |
| Rust host tests | NOT RUN | No `rustc` executable available in preparation environment. |
| no_std compile | NOT RUN | Requires the Rust toolchain; the script is included. |
| Pinned Rust 1.91.1 / x86_64-unknown-none build | NOT RUN | Toolchain/target sysroot unavailable here. |
| `git diff --check` | NOT RUN HERE | Guarded installer performs it against the user's checkout. |
| QEMU | NOT RUN | No QEMU executable available. |
| Hardware / ring-3 / syscall / IPC tests | NOT RUN | No boot/runtime validation performed. |

## Host test command

From `ExileKernel/` after installation:

```sh
python3 scripts/audit_g5.py
python3 scripts/test_g5.py
```

`test_g5.py` compiles the G5 modules together with the real D5 dependencies, runs host-model tests, and performs a host-target no_std metadata compile. These are not hardware tests.

## Important acceptance gap

The package does not claim that the live kernel entry path invokes `g5::integration` for every syscall. The runtime call site, per-CPU syscall state, user-originated exception GS handling, TSS RSP0 synchronization, and controlled QEMU user process test remain prerequisites. Do not mark G5 accepted until these are integrated and validated.
