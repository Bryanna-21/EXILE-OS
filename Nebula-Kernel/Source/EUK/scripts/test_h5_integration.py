#!/usr/bin/env python3
"""Regression assertions for H5 boundaries and explicit H4 lifecycle separation."""
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
h5 = ROOT / "src" / "h5"
coordinator = (h5 / "coordinator.rs").read_text()
worker = (h5 / "worker.rs").read_text()
kernel = (ROOT / "src" / "kernel.rs").read_text()
h4 = (ROOT / "src" / "h4" / "mod.rs").read_text()
assert re.search(r"reclaimer\s*\.\s*plan", coordinator)
assert re.search(r"reclaimer\s*\.\s*reclaim", coordinator)
assert "H4Session" not in coordinator
assert "D5" not in coordinator and "d5" not in coordinator.lower()
assert "no_std" not in worker or "thread" in worker
assert '#[cfg(euk_h5)]' in kernel and "h5::" not in kernel
assert "explicit euk_h4 cfg" in h4
assert "pages_relinquished" in coordinator
assert "not a claim that H1 physical free pages rose" in coordinator
print("H5/H1-H4 integration boundary regression passed")
