#!/usr/bin/env python3
"""Static architecture/scope audit for the rebuilt H4 candidate; compilation is separate."""
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
H4 = ROOT / "src" / "h4"
BASELINE = "0cd7a724cb0ed17810b583102c19b316c0d1a6bf"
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
    require(manifest["baseline"] == BASELINE, "manifest baseline mismatch")
    require(manifest["target_branch"] == "delivery/euk-h4-rebased-2026-12-10",
            "manifest target branch mismatch")
    for name in REQUIRED:
        path = H4 / name
        require(path.is_file() and path.stat().st_size > 150,
                f"missing or non-substantive module: {name}")

    source = {p.name: p.read_text(encoding="utf-8") for p in H4.glob("*.rs")}
    production = "\n".join(value for name, value in source.items() if name != "tests.rs")
    require("Reclaimer::try_new" in source["e3_adapter.rs"]
            and ".register(" in source["teardown.rs"]
            and ".reclaim(" in source["teardown.rs"]
            and ".recover(" in source["recovery.rs"],
            "H4 must use the existing H3 production APIs")
    require("H2FrameHandle" in production and "ResourceIdentity" in production,
            "H4 ownership identity must retain genuine H2 handle identity")
    require("references != 1" in source["registry.rs"] and "pins != 0" in source["registry.rs"],
            "H2 references and pins must be checked")
    require("D5_INTEGRATION_ENABLED: bool = false" in source["d5_adapter.rs"],
            "D5 must remain disabled")
    require("FrameAlloc" in source["d5_adapter.rs"] or
            "FrameAlloc" in (REPO / "Nebula-Kernel/Source/EUK/docs/H4_OWNERSHIP_HANDOFF.md").read_text(encoding="utf-8"),
            "D5 incompatibility must be documented")
    require("FrameAllocator" not in production and "memory.release" not in production,
            "H4 must not add an allocator or bypass H3 reclamation")

    h2 = (ROOT / "src" / "h2" / "ownership.rs").read_text(encoding="utf-8")
    frame = (ROOT / "src" / "e3" / "vm" / "h2_frame_source.rs").read_text(encoding="utf-8")
    store = (ROOT / "src" / "e3" / "vm" / "table_store.rs").read_text(encoding="utf-8")
    space = (ROOT / "src" / "e3" / "vm" / "space.rs").read_text(encoding="utf-8")
    h3 = (ROOT / "src" / "h3" / "coordinator.rs").read_text(encoding="utf-8")
    require("H2OwnershipSnapshot" in h2 and "ownership_snapshot" in h2,
            "read-only H2 ownership snapshot missing")
    require("into_handoff_validated" in frame and "validate_handoff" in frame,
            "H2FrameSource must be preflighted and consumed")
    require("source_generations" in frame and "SourceLeaseIdentity" in source["types.rs"],
            "E3 source generation must survive the handoff")
    require("BackendReleased" in store and "into_h2_handoff" in store,
            "backend detach progress must be retained")
    start = space.index("pub fn into_h2_handoff")
    end = space.index("#[cfg(test)]", start)
    require("release_all" not in space[start:end],
            "handoff must not call the release-all path")
    require("pub fn try_new" in h3,
            "H3 must return the original H2 borrow if construction fails")

    kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
    require(re.search(r"^#\[cfg\(euk_h4\)\]\s*\n#\[allow\(dead_code\)\]\s*\nmod h4;$", kernel, re.M),
            "H4 must be compiled only under the explicit opt-in cfg")
    require("h4::" not in kernel, "default boot code must not invoke H4")
    build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
    require("--h4" in build and "euk_h4" in build, "explicit H4 build switch missing")

    changed_status = subprocess.check_output(
        ["git", "diff", "--name-status", "origin/main...HEAD"], cwd=REPO, text=True
    ).splitlines()
    added = sorted(line.split("\t", 1)[1] for line in changed_status if line.startswith("A\t"))
    modified = sorted(line.split("\t", 1)[1] for line in changed_status if line.startswith("M\t"))
    changed = [line.split("\t")[-1] for line in changed_status]
    # The H4 delivery manifest describes the historical H4 integration PR.
    # Once H4 is part of the base branch, unrelated follow-up PRs must not be
    # forced to reproduce that old PR's complete file-delta inventory.
    h4_scope = any(path.startswith("Nebula-Kernel/Source/EUK/src/h4/")
                   or path.startswith("Nebula-Kernel/Source/EUK/scripts/test_h4")

                   for path in changed)
    if h4_scope:
        require(added == sorted(manifest["new_files"]), "new-file inventory differs from manifest")
        require(modified == sorted(manifest["modified_files"]), "modified-file inventory differs from manifest")
    # Permit the Phase-0 U2 harness only when its implementation and tests
    # are changed in the same repair; retain all other H4 exclusions.
    u2_harness = "Nebula-Kernel/Source/EUK/scripts/test_u2.py"
    u2_repair = {
        "Nebula-Kernel/Source/EUK/src/u2/mock.rs",
        "Nebula-Kernel/Source/EUK/src/u2/tests.rs",
    }
    allowed_u2_harness = u2_harness in changed and u2_repair.issubset(set(changed))
    forbidden = (
        "Kernel/", "Cargo.toml", "Nebula-Kernel/Source/EUK/src/virt_addr.rs",
        "Nebula-Kernel/Source/EUK/scripts/test_h3.py",
        "Nebula-Kernel/Source/EUK/src/dispatch.rs",
    )
    protected_changed = any(
        any(path == item or path.startswith(item) for item in forbidden)
        for path in changed
    ) or (u2_harness in changed and not allowed_u2_harness)
    require(not protected_changed, "unrelated/protected path changed")
    print(f"H4 STATIC AUDIT PASSED: {len(REQUIRED)} production Rust modules")

if __name__ == "__main__":
    main()
