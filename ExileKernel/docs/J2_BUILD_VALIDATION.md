# J2 build validation

Pinned toolchain convention: Rust 1.91.1, `x86_64-unknown-none`, as used by the existing EUK workflows. `python3 ExileKernel/scripts/build.py --j2` compiles the opt-in module and implies J1/I1/G3. `python3 ExileKernel/scripts/build.py` remains the unchanged default build.

No Rust compiler or full repository checkout is available in the packaging environment. Python syntax, workflow YAML parsing, and package hashes were checked; the repository static audit, Rust host tests, no_std compile, default/opt-in kernel builds, regression suites, QEMU and physical hardware validation are **NOT RUN** and must be executed by the supplied CI/local commands.

Repository formatting policy: Rust 1.91.1 `rustfmt --edition 2024 --config skip_children=true` is used for the changed J1/J2 modules. `J2_MANIFEST.json` records the installed source hashes and byte counts after formatting.
