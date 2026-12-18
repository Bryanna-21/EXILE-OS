
#!/usr/bin/env python3
"""Compile and run J3 against the actual J1/J2/IRQ production source modules."""
import pathlib, subprocess, sys, tempfile
ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import j3_common

REQUIRED = [
    "admits_only_a_live_j2_bound_vector", "rejects_exception_and_reserved_vectors",
    "rejects_duplicate_active_delivery_identity", "handler_unavailable_after_j2_unregister_is_rejected",
    "handler_becoming_unavailable_during_j2_unregistration_is_rejected",
    "recording_irq_outcome_does_not_invoke_the_handler",
    "outcome_requires_an_explicit_dispatch_start_marker",
    "unsupported_irq_outcome_retains_delivery_for_recovery",
    "dispatch_invokes_handler_through_existing_irq_table", "unhandled_handler_result_remains_acknowledgeable",
    "wrong_owner_acknowledgement_is_rejected_without_mutation",
    "acknowledgement_completes_exactly_once_and_stales_handle",
    "deferred_completion_retains_owner_and_completes_once",
    "deferred_queue_capacity_exhaustion_is_atomic",
    "cancellation_before_dispatch_releases_one_inflight_slot",
    "cancellation_during_deferred_state_removes_queue_entry",
    "timeout_expiration_retains_delivery_for_recovery",
    "deferred_timeout_can_be_recovered_without_losing_queue_ownership",
    "stale_generation_cannot_complete_reused_slot",
    "in_flight_limit_rejects_without_partial_publication",
    "registry_capacity_exhaustion_does_not_publish_a_second_record",
    "invalid_deadline_and_excessive_timeout_are_rejected", "clock_regression_is_rejected",
    "failed_defer_does_not_change_acknowledgement_state",
    "binding_identity_is_checked_again_when_recording_outcome", "irq_table_missing_owner_fails_closed",
    "audit_detects_inflight_accounting_corruption",
    "statistics_report_bounded_inflight_and_high_water",
    "dispatch_cannot_be_cancelled_as_if_it_never_ran",
    "expired_delivery_rejects_late_irq_outcome_for_recovery",
    "audit_matches_queue_and_inflight_counts_after_defer",
]

with tempfile.TemporaryDirectory(prefix="euk-j3-") as temp:
    work = pathlib.Path(temp)
    exe = j3_common.build_test(work)
    source = (ROOT / "src/j3/tests.rs").read_text(encoding="utf-8")
    missing = [name for name in REQUIRED if f"fn {name}" not in source]
    if missing:
        raise SystemExit("Missing J3 Rust tests: " + ", ".join(missing))
    listing = subprocess.run([str(exe), "--list", "--format=terse"], check=True,
                             capture_output=True, text=True).stdout.splitlines()
    count = sum(line.endswith(": test") for line in listing)
    if count < len(REQUIRED):
        raise SystemExit(f"expected at least {len(REQUIRED)} J3 tests; found {count}")
    run = subprocess.run([str(exe), "--test-threads=1"], capture_output=True, text=True)
    print(run.stdout, end="")
    if run.returncode:
        print(run.stderr, end="")
        raise SystemExit("J3 host tests FAILED")
    j3_common.check_no_std(work)
print(f"J3 host tests and warnings-denied no_std compile PASS ({count} combined tests).")
