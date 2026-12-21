#!/usr/bin/env python3
"""H5 source, boundary, manifest and integration audit; not a compilation claim."""
from pathlib import Path
import json
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
H5 = ROOT / "src" / "h5"
REQUIRED = (
    "mod.rs", "error.rs", "config.rs", "sample.rs", "pressure.rs", "policy.rs",
    "rate_limit.rs", "lifecycle.rs", "worker.rs", "telemetry.rs",
    "coordinator.rs", "audit.rs", "tests.rs",
)
def require(ok, message):
    if not ok:
        raise SystemExit("H5 audit failed: " + message)

def main():
    manifest = json.loads((ROOT / "docs" / "H5_IMPLEMENTATION_MANIFEST.json").read_text())
    for name in REQUIRED:
        p = H5 / name
        require(p.is_file() and p.stat().st_size > 180, f"missing/non-substantive Rust file {name}")
    production = "\n".join((H5 / n).read_text() for n in REQUIRED if n != "tests.rs")
    coordinator = (H5 / "coordinator.rs").read_text()
    require(re.search(r"reclaimer\s*\.\s*plan", coordinator)
            and re.search(r"reclaimer\s*\.\s*reclaim", coordinator),
            "H5 must use real H3 planner and reclaimer APIs")
    require("reclaimer.audit" in coordinator, "H3 audit must run after a bounded work batch")
    require("PressureSample" in coordinator and "sample_max_age_ticks" in coordinator,
            "freshness validation missing")
    require("max_reclaims_per_step" in production, "bounded configurable response budget missing")
    require("recovery_samples" in production and "cooldown_ticks" in production,
            "hysteresis/cooldown policy missing")
    require("H2Memory" not in production and "FrameAllocator" not in production,
            "H5 must not own H1/H2 memory")
    require("FrameToken" not in production and "H2FrameHandle" not in production,
            "H5 must not manufacture or retain ownership handles")
    require("H4Session" not in production and "d5" not in production.lower(),
            "H5 must not auto-activate H4 or D5")
    kernel = (ROOT / "src" / "kernel.rs").read_text()
    require(re.search(r"#\[cfg\(euk_h5\)\]\s*#\[allow\(dead_code\)\]\s*mod h5;", kernel),
            "H5 module must be opt-in only")
    require("h5::" not in kernel, "default boot must not invoke H5")
    build = (ROOT / "scripts" / "build.py").read_text()
    require("--h5" in build and "euk_h5" in build, "explicit build switch missing")
    require(manifest["baseline"] == "706a0e8dab5f0c0bbb1c8b100d09f2e78b473f91",
            "manifest baseline mismatch")
    changed = subprocess.check_output(
        ["git", "diff", "--name-only", "origin/main...HEAD"], cwd=REPO, text=True
    ).splitlines()
    # Only the adapter registration and implementation may extend H2 here.
    adapter_paths = {
        "Nebula-Kernel/Source/EUK/src/h2/mod.rs",
        "Nebula-Kernel/Source/EUK/src/h2/nebula_adapter.rs",
    }
    forbidden = ("Kernel/", "Nebula-Kernel/Source/EUK/src/frame_alloc.rs", "Nebula-Kernel/Source/EUK/src/h2/",
                 "Nebula-Kernel/Source/EUK/src/h3/", "Nebula-Kernel/Source/EUK/src/h4/")
    protected_changes = [p for p in changed if p not in adapter_paths and p.startswith(forbidden)]
    require(not protected_changes, "protected H1-H4 path changed: " + ", ".join(protected_changes))
    print(f"H5 static architecture audit passed: {len(REQUIRED)-1} production Rust modules")
if __name__ == "__main__":
    main()
