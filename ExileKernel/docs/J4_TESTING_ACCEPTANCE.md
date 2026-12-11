# J4 Testing and Acceptance

The Rust test module contains 56 named cases exercising the actual J4 implementation source. `scripts/test_j4.py` compiles those files as a host test binary with warnings denied, runs the tests, and separately compiles the J4 core as `no_std` with warnings denied. `scripts/test_j4_integration.py` checks default isolation and invokes the repository's actual default and `--j4` kernel builds.

Validation categories must remain distinct:

- Static audit: manifest hashes, source boundaries, branch ancestry, and protected paths.
- Host tests: only when `test_j4.py` executes successfully with the pinned Rust compiler.
- `no_std` closure: only when its separate compiler invocation succeeds.
- Native image builds: default and `--j4` are separate build invocations.
- QEMU and physical hardware: not part of J4 and not performed.

At package creation, Python syntax and archive integrity are checked. Rust tests, `no_std`, native kernel builds, and predecessor regressions are marked NOT RUN because `rustc` is unavailable in the packaging environment.
