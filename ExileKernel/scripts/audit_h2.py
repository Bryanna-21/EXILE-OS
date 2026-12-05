#!/usr/bin/env python3
"""Static H2 delivery audit; intentionally independent of Rust tooling."""
from pathlib import Path
import re
ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src" / "h2"
required = ["mod.rs", "error.rs", "owner.rs", "constraints.rs", "handle.rs", "pin.rs", "metadata.rs", "refcount.rs", "stats.rs", "ownership.rs", "provider.rs", "page_table.rs", "process.rs", "rollback.rs", "reservation.rs", "diagnostics.rs", "audit.rs", "lifecycle.rs", "fragmentation.rs", "metadata_audit.rs", "transaction.rs", "tests.rs", "tests_extra.rs"]
for name in required:
    p = SRC / name
    if not p.is_file() or p.stat().st_size < 100:
        raise SystemExit(f"missing or undersized H2 implementation file: {p}")
text = (SRC / "ownership.rs").read_text()
for symbol in ("allocate_aligned", "references", "pending_release", "pub fn retain", "pub fn pin", "pub fn unpin", "pub fn release", "pub fn audit", "checked_add"):
    if symbol not in text:
        raise SystemExit(f"H2 ownership contract missing {symbol}")
if re.search(r"\bunsafe\b|TODO|todo!\(|unimplemented!\(", text):
    raise SystemExit("unsafe/placeholder marker found in H2 ownership core")
print(f"H2 STATIC AUDIT PASSED: {len(required)} Rust files present")
