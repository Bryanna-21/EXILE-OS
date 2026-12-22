#!/usr/bin/env python3
"""Static architecture and repository-integration audit for the H3 overlay."""
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
H3 = ROOT / "src" / "h3"
REQUIRED = (
    "mod.rs", "error.rs", "config.rs", "state.rs", "record.rs", "registry.rs",
    "candidate.rs", "eligibility.rs", "policy.rs", "priority.rs", "coordinator.rs",
    "planner.rs", "transaction.rs", "executor.rs", "rollback.rs", "deferred.rs",
    "pin_check.rs", "reference_check.rs", "owner_check.rs", "generation.rs",
    "accounting.rs", "statistics.rs", "diagnostics.rs", "audit.rs", "pressure.rs",
    "reclaim_queue.rs", "reservation.rs", "recovery.rs",
)

def require(ok: bool, message: str) -> None:
    if not ok:
        raise SystemExit("H3 audit failed: " + message)

def main() -> None:
    for name in REQUIRED:
        path = H3 / name
        require(path.is_file() and path.stat().st_size > 100,
                f"missing/empty production module {name}")

    source = {p.name: p.read_text(encoding="utf-8") for p in H3.glob("*.rs")}
    joined = "\n".join(source.values())
    production = "\n".join(v for k, v in source.items() if k != "tests.rs")

    require("H2Memory" in joined and "memory.release(handle)" in joined,
            "H3 must relinquish frames only through H2")
    require("FrameAllocator::new" not in production
            and "struct FrameAllocator" not in production,
            "H3 must not create or instantiate a second H1 allocator")
    require("PinGuard" in joined and "memory.unpin" in joined,
            "H2 pin guards must be tracked")
    require("references" in joined and "reservations.overlaps" in joined,
            "reference and reservation exclusion missing")
    require("RollbackPending" in joined and "last_error" in joined,
            "failed releases must remain recoverable")
    require("unsafe" not in joined, "H3 source should not need unsafe memory access")

    policy = source["policy.rs"]
    coordinator = source["coordinator.rs"]
    require("Priority::Critical as u64" in policy
            and "saturating_sub(candidate.priority as u64)" in policy,
            "conservative policy must rank lower-importance allocations first")
    require(coordinator.count("self.policy().permits(&candidate)") >= 2,
            "direct reclaim and request paths must enforce conservative policy")
    require("pages_relinquished" in coordinator,
            "outcome accounting must not claim H2 frames were physically freed")

    kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
    require(re.search(r"^mod h3;$", kernel, re.M) is not None,
            "run apply_h3.py to register dormant H3 module")
    require("h3::" not in kernel,
            "H3 must not be invoked from the kernel boot path")

    for script in ("audit_h3.py", "test_h3.py", "test_apply_h3.py"):
        require((ROOT / "scripts" / script).is_file(),
                f"required H3 validation script missing: {script}")

    focused = (ROOT / "scripts" / "test_f4.py").read_text(encoding="utf-8")
    combined = (ROOT / "scripts" / "test.py").read_text(encoding="utf-8")
    require('"h2", ROOT / "src" / "h2" / "mod.rs"' in focused,
            "focused F4 harness must declare H2 for E3's H2 adapter")
    require('"h2", root / "src" / "h2" / "mod.rs"' in combined,
            "combined Mission F harness must declare H2 for E3's H2 adapter")

    workflow = (ROOT.parents[2] / ".github" / "workflows" / "pipeline.yml").read_text(encoding="utf-8")
    action = (ROOT.parents[2] / ".github" / "actions" / "euk" / "action.yml").read_text(encoding="utf-8")
    require("./.github/actions/euk" in workflow and 'python3 "$S/test_h3.py"' in action,
            "consolidated GitHub Actions pipeline must execute the H3 host/no_std validation")
    print(f"H3 STATIC AND INTEGRATION AUDIT PASSED: {len(REQUIRED)} production Rust modules")

if __name__ == "__main__":
    main()
