#!/usr/bin/env python3
"""Run production failure-path tests for backend detach and H3 registration/recovery."""
from pathlib import Path
import subprocess
import sys

root = Path(__file__).resolve().parents[1]
source = (root / "src" / "h4" / "tests.rs").read_text(encoding="utf-8")
for case in (
    "partial_backend_detachment_is_recoverable_without_losing_handles",
    "h3_registration_failure_returns_the_same_live_handle_for_retry",
    "h3_rejects_pinned_and_referenced_resources_until_released",
    "h3_rollback_pending_is_recovered_through_existing_reclaimer",
):
    if f"fn {case}" not in source:
        raise SystemExit(f"missing production failure/recovery test: {case}")
subprocess.run([sys.executable, root / "scripts" / "test_h4.py"], check=True)
