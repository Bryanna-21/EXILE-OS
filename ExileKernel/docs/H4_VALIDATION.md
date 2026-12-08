# H4 validation matrix

| Check | Command | Evidence |
|---|---|---|
| Static architecture audit | python3 ExileKernel/scripts/audit_h4.py | CI step |
| H4 production host tests | python3 ExileKernel/scripts/test_h4.py | Rust test output |
| E3/H2/H3 integration tests | python3 ExileKernel/scripts/test_h4_integration.py | Rust test output |
| Failure/recovery tests | python3 ExileKernel/scripts/test_h4_failure_recovery.py | Rust test output |
| Apply allowlist tests | python3 ExileKernel/scripts/test_apply_h4.py | Python output |
| H1/H2/H3 regressions | existing audit/test scripts | CI steps |
| no_std H4 kernel compile | python3 ExileKernel/scripts/build.py --h4 --test-exit | kernel build output |
| Default kernel compile | python3 ExileKernel/scripts/build.py --test-exit | kernel build output |
| Diff whitespace | git diff --check | CI step |
| ZIP extraction/checksums | python3 ExileKernel/scripts/package_h4.py | package script output |

Host tests are not kernel runtime evidence. The H4 milestone does not claim QEMU hardware teardown behavior or SMP reclamation.
