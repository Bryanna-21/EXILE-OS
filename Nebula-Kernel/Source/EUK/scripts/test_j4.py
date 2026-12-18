#!/usr/bin/env python3
"""Run 56 tests compiled from the delivered J4 implementation source."""
from pathlib import Path
import subprocess, sys, tempfile
ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import j4_common
REQUIRED = [
"controller_registration_publishes_one_record","duplicate_controller_identity_is_rejected","zero_controller_identity_is_rejected","foreign_controller_handle_is_rejected","controller_retirement_is_blocked_by_route","controller_handle_stales_after_retirement","controller_capacity_is_bounded","source_registration_publishes_one_record","duplicate_source_identity_is_rejected","reserved_source_is_rejected","zero_source_owner_is_rejected","source_retirement_is_blocked_by_route","source_handle_stales_after_retirement","trigger_capability_mismatch_is_rejected","polarity_capability_mismatch_is_rejected","broadcast_destination_requires_capability","msi_source_is_denied_by_conservative_policy","incompatible_source_controller_pair_is_denied","route_prepare_is_reserved_not_active","route_commit_publishes_once","route_abort_releases_reservation","double_abort_is_rejected","one_source_cannot_be_routed_twice","active_route_prevents_conflicting_second_route","wrong_route_owner_cannot_retire","route_retirement_is_exactly_once","stale_route_handle_is_rejected","foreign_route_handle_is_rejected","route_slot_generation_changes_after_reuse","transaction_capacity_is_bounded","route_capacity_is_bounded","policy_route_limit_is_enforced","audit_is_clean_after_prepare","audit_is_clean_after_abort","audit_is_clean_after_commit_and_retire","statistics_track_high_water","zero_transaction_owner_is_rejected","foreign_transaction_handle_is_rejected","stale_transaction_after_commit_is_rejected","source_owner_is_preserved_in_route","hardware_operations_are_explicitly_unsupported","controller_kind_does_not_activate_hardware","route_transaction_does_not_publish_until_commit","generation_overflow_retires_slot_without_wrapping","checked_accounting_rejects_counter_overflow","audit_marks_inconsistent_records","capabilities_reject_unknown_mask_bits","recovery_required_transaction_aborts_explicitly","recovery_required_transaction_cannot_commit","failed_prepare_is_accounted_and_diagnosed","diagnostic_ring_retains_only_bounded_recent_records","ownership_token_rejects_foreign_registry_and_wrong_owner","zero_controller_owner_is_rejected","controller_retirement_checks_owner","source_retirement_checks_owner","recovery_required_route_blocks_duplicate_reservation"
]
with tempfile.TemporaryDirectory(prefix="euk-j4-tests-") as tmp:
    out = Path(tmp)
    exe = j4_common.compile_rust(out, True)
    tests = (ROOT / "src/j4/tests.rs").read_text(encoding="utf-8")
    missing = [name for name in REQUIRED if f"fn {name}" not in tests]
    if missing: raise SystemExit("Missing required tests: " + ", ".join(missing))
    listing = subprocess.run([str(exe), "--list", "--format=terse"], check=True, capture_output=True, text=True).stdout.splitlines()
    count = sum(line.endswith(": test") for line in listing)
    if count < len(REQUIRED): raise SystemExit(f"Expected {len(REQUIRED)} tests, found {count}")
    run = subprocess.run([str(exe), "--test-threads=1"], capture_output=True, text=True)
    print(run.stdout, end="")
    if run.returncode:
        print(run.stderr, end=""); raise SystemExit("J4 Rust host tests FAILED")
    j4_common.compile_rust(out / "nostd", False)
print(f"J4 host tests and warnings-denied no_std compile PASS ({count} tests).")
