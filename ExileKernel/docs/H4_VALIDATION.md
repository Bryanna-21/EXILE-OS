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


## Baseline-only U3 host-test exception

The U3 host test runner is not executed by this H4 workflow because the reviewed H4 baseline already contains a Rust exhaustiveness error in `src/u3/stack_vm.rs`: `Slot::Quarantined` is not covered in the match at line 382. The file is byte-for-byte identical to baseline commit `750acc55ace35618798dd47625f59518f8747bc0`. H4 does not alter U3 production sources; CI verifies that the entire `ExileKernel/src/u3` tree remains unchanged and runs the U4 suite. This is disclosed as a pre-existing U3 validation blocker, not reported as a passing U3 test.
The U4 host test runner also compiles the same U3 stack VM module and therefore stops at that same baseline exhaustiveness error before reaching U4 assertions. H4 therefore verifies the U4 source tree is unchanged from the H4 baseline rather than claiming the U4 host suite passed.