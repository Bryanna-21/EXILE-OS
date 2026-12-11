import pathlib, subprocess, sys, tempfile
ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import j2_common
with tempfile.TemporaryDirectory(prefix="euk-j2-") as temp:
    work = pathlib.Path(temp)
    exe = j2_common.build_test(work)
    listing = subprocess.run([str(exe), "--list", "--format=terse"], check=True, capture_output=True, text=True).stdout.splitlines()
    count = sum(line.endswith(": test") for line in listing)
    required = [
        "binds_all_vectors_through_real_irq_table", "j1_release_is_blocked_until_all_handlers_are_removed",
        "begin_unregistration_does_not_claim_the_handler_is_already_removed",
        "successful_unregistration_retires_generation_and_stales_handle", "foreign_registry_rejects_binding_capability",
        "second_binding_for_same_j1_lease_is_rejected", "capacity_exhaustion_does_not_claim_the_j1_lease",
        "wrong_j1_lease_cannot_unregister_a_binding", "foreign_j1_registry_handle_is_rejected_before_irq_cleanup",
        "partial_multi_vector_registration_rolls_back_before_returning_error",
        "registration_failure_on_first_vector_leaves_no_j2_obligation",
        "partial_registration_rollback_failure_is_retained_and_recoverable",
        "audit_detects_missing_irq_owner_and_recovery_is_idempotent",
        "busy_unregistration_retains_owner_and_j1_obligation_then_recovers", "generation_never_wraps_and_retires_slot",
        "statistics_saturate", "reserved_vectors_are_rejected", "exception_vectors_are_rejected",
        "duplicate_vectors_are_rejected", "foreign_or_generationless_g3_vector_lease_is_rejected",
        "invalid_registry_tag_is_rejected",
        "dispatch_adapter_keeps_existing_dispatch_authoritative",
    ]
    source = (ROOT / "src/j2/tests.rs").read_text(encoding="utf-8")
    missing = [name for name in required if f"fn {name}" not in source]
    if missing:
        raise SystemExit("Missing J2 Rust tests: " + ", ".join(missing))
    if len(required) < 15:
        raise SystemExit("J2 failure-path test inventory unexpectedly small")
    run = subprocess.run([str(exe), "--test-threads=1"], capture_output=True, text=True)
    print(run.stdout, end="")
    if run.returncode:
        print(run.stderr, end="")
        raise SystemExit("J2 host tests FAILED")
    j2_common.check_no_std(work)
print(f"J2 real-source host tests PASS ({count} combined IRQ/J1/J2 tests); no_std warnings-denied compile PASS.")
