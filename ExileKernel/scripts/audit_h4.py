#!/usr/bin/env python3
"""Static safety and delivery audit for H4; compilation is performed separately."""
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parent
H4 = ROOT / "src" / "h4"
REQUIRED = (
    "mod.rs", "error.rs", "types.rs", "lifecycle.rs", "owner.rs", "resource.rs",
    "registry.rs", "transaction.rs", "validation.rs", "d5_adapter.rs",
    "e3_adapter.rs", "teardown.rs", "handoff.rs", "recovery.rs",
    "diagnostics.rs", "statistics.rs", "generation.rs", "audit.rs", "tests.rs",
)

def require(condition: bool, message: str) -> None:
    if not condition:
        raise SystemExit("H4 audit failed: " + message)

def main() -> None:
    manifest = json.loads((REPO / "H4_MANIFEST.json").read_text(encoding="utf-8"))
    require(manifest["baseline"] == "750acc55ace35618798dd47625f59518f8747bc0",
            "manifest baseline mismatch")
    require(manifest["target_branch"] == "delivery/euk-h4-teardown-integration-2026-12-08",
            "manifest target branch mismatch")
    changed = subprocess.check_output(
        ["git", "diff", "--name-status", manifest["baseline"] + "...HEAD"],
        cwd=REPO, text=True).splitlines()
    added = sorted(line.split("\t", 1)[1] for line in changed if line.startswith("A\t"))
    modified = sorted(line.split("\t", 1)[1] for line in changed if line.startswith("M\t"))
    require(added == sorted(manifest["new_files"]), "tracked new-file inventory differs from manifest")
    require(modified == sorted(manifest["modified_files"]), "modified-file inventory differs from manifest")
    require(len(added) >= manifest["minimum_new_tracked_files"], "minimum new tracked file count not met")
    for name in REQUIRED:
        path = H4 / name
        require(path.is_file() and path.stat().st_size > 150,
                f"missing or non-substantive module: {name}")

    source = {p.name: p.read_text(encoding="utf-8") for p in H4.glob("*.rs")}
    production = "\n".join(value for name, value in source.items() if name != "tests.rs")
    require(("Reclaimer::try_new" in source["e3_adapter.rs"] or "Reclaimer::new" in source["e3_adapter.rs"])
            and ".register(" in source["teardown.rs"]
            and ".reclaim(" in source["teardown.rs"]
            and ".recover(" in source["recovery.rs"],
            "H4 must call the existing H3 production API")
    require("H2FrameHandle" in production and "ResourceIdentity" in production,
            "H4 ownership identity must retain real H2 handle identity")
    require("references != 1" in source["owner.rs"] and "pins != 0" in source["owner.rs"],
            "H2 references and pins must be checked before H3 registration")
    require("D5_INTEGRATION_ENABLED: bool = false" in source["d5_adapter.rs"],
            "D5 must remain disabled")
    require("FrameAlloc" in source["d5_adapter.rs"] or "FrameAlloc" in
            (REPO / "ExileKernel" / "docs" / "H4_OWNERSHIP_HANDOFF.md").read_text(encoding="utf-8"),
            "D5 incompatibility must be documented")
    require("FrameAllocator" not in production and "memory.release" not in production,
            "H4 must not create an allocator or bypass H3 reclamation")

    source_h2 = (ROOT / "src" / "h2" / "ownership.rs").read_text(encoding="utf-8")
    source_frame = (ROOT / "src" / "e3" / "vm" / "h2_frame_source.rs").read_text(encoding="utf-8")
    source_store = (ROOT / "src" / "e3" / "vm" / "table_store.rs").read_text(encoding="utf-8")
    source_space = (ROOT / "src" / "e3" / "vm" / "space.rs").read_text(encoding="utf-8")
    require("ownership_snapshot" in source_h2, "H2 read-only per-handle ownership snapshot missing")
    require("into_handoff_validated" in source_frame and "validate_handoff" in source_frame,
            "H2FrameSource must be consumed after full handle preflight")
    require("source_generations" in source_frame and "SourceLeaseIdentity" in source["types.rs"],
            "E3 lease slot generation must survive the handoff alongside H2 identity")
    require("BackendReleased" in source_store and "into_h2_handoff" in source_store,
            "backend detach progress must be retained per table")
    start = source_space.index("pub fn into_h2_handoff")
    end = source_space.index("#[cfg(test)]", start)
    require("release_all" not in source_space[start:end],
            "handoff must not call the release-all path")

    kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
    require(re.search(r"^#\[cfg\(euk_h4\)\]\s*\n#\[allow\(dead_code(?:,\s*unused_imports)?\)\]\s*\nmod h4;$", kernel, re.M),
            "H4 module must be explicitly opt-in")
    require("h4::" not in kernel, "default boot code must not invoke H4")
    build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
    require("--h4" in build and "euk_h4" in build, "explicit H4 build switch missing")

    for name in ("test_h4.py", "audit_h4.py", "test_h4_integration.py",
                 "test_h4_failure_recovery.py", "apply_h4.py", "test_apply_h4.py",
                 "package_h4.py"):
        require((ROOT / "scripts" / name).is_file(), f"required script missing: {name}")
    print(f"H4 STATIC AUDIT PASSED: {len(REQUIRED)} production Rust modules")

if __name__ == "__main__":
    main()
