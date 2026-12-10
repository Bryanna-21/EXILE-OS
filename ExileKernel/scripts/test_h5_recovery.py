#!/usr/bin/env python3
"""Check the failure, retry, shutdown and recovery cases remain in the implementation."""
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
tests = (ROOT / "src" / "h5" / "tests.rs").read_text()
required = (
    "pressure_escalates_immediately_and_recovers_with_hysteresis",
    "worker_lifecycle_rejects_duplicate_start_and_running_shutdown",
    "duplicate_samples_are_coalesced_and_stale_samples_rejected",
    "cooldown_suppresses_a_second_distinct_pressure_sample",
    "shutdown_blocks_more_work_and_restart_is_explicit",
    "pinned_h3_candidate_is_not_reclaimed_and_reports_no_progress",
    "sequence_regression_is_rejected_without_a_second_reclaim_batch",
)
for name in required:
    if f"fn {name}" not in tests:
        raise SystemExit(f"missing H5 regression case: {name}")
print(f"H5 lifecycle/failure test inventory passed: {len(required)} named cases")
