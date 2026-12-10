# H4 validation matrix

The rebuilt branch must pass these checks before it is considered merge-ready.

| Check | Command | Evidence required |
|---|---|---|
| Baseline and protected-path audit | workflow baseline step | CI log |
| H4 static architecture audit | `python3 ExileKernel/scripts/audit_h4.py` | CI log |
| H4 production host tests | `python3 ExileKernel/scripts/test_h4.py` | Rust 1.91.1 test output |
| E3/H2/H3 integration regression | `python3 ExileKernel/scripts/test_h4_integration.py` | Rust 1.91.1 test output |
| Failure/recovery regression | `python3 ExileKernel/scripts/test_h4_failure_recovery.py` | Rust 1.91.1 test output |
| H4 no_std dependency closure | `python3 ExileKernel/scripts/test_h4_nostd.py` | `x86_64-unknown-none`, warnings denied |
| H1/H2/H3 regression | existing audit and H2 host test scripts | CI logs |
| Default kernel build | `python3 ExileKernel/scripts/build.py --test-exit` | build output |
| Opt-in H4 kernel build | `python3 ExileKernel/scripts/build.py --h4` | build output |
| Whitespace and protected paths | `git diff --check` and workflow scope audit | CI log |

The package checksum and extraction checks do not substitute for any of these build or runtime checks.

No QEMU runtime teardown test or physical-hardware behavior is claimed by this package. H4 does not introduce SMP reclamation or activate teardown from the default boot path.
