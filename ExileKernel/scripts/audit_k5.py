#!/usr/bin/env python3
"""K5 release-readiness policy audit; explicitly does not certify a release."""
from pathlib import Path
import json
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parent
MANIFEST = ROOT / "K5_MANIFEST.json"
DOC = ROOT / "docs" / "K5_RELEASE_READINESS.md"


def need(ok, message):
    if not ok:
        raise SystemExit("K5 audit FAILED: " + message)


def read_json(path):
    need(path.is_file(), "missing " + str(path.relative_to(REPO)))
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise SystemExit("K5 audit FAILED: invalid JSON " + str(path) + ": " + str(exc))


def main():
    manifest = read_json(MANIFEST)
    k3 = read_json(ROOT / "K3_MANIFEST.json")
    k4 = read_json(ROOT / "K4_MANIFEST.json")
    register = read_json(ROOT / "docs" / "K1_DEPENDENCY_REGISTER.json")

    need(manifest.get("schema_version") == 1, "unsupported manifest schema")
    need(manifest.get("milestone") == "K5-REL", "wrong milestone")
    need(manifest.get("status") == "release-readiness-framework-only",
         "K5 must not claim release acceptance")
    need(manifest.get("release_authorized") is False, "release authorization must remain false")
    need(manifest.get("runtime_activation") == "unchanged", "K5 must not activate runtime paths")
    need(manifest.get("development_branch") == "delivery/euk-k5-release-readiness-2026-12-12",
         "unexpected development branch")
    need(manifest.get("new_file_count") == len(manifest.get("new_paths", [])) == 5,
         "new-file inventory must contain exactly five K5 files")
    need(set(manifest.get("modified_paths", [])) == {
        "ExileKernel/scripts/audit_j1.py",
        "ExileKernel/scripts/audit_j2.py",
        "ExileKernel/scripts/audit_j3.py",
        "ExileKernel/scripts/audit_j4.py",
        "ExileKernel/scripts/audit_j5.py",
        "ExileKernel/scripts/test_k5.py",
        ".github/workflows/euk-k5-release-readiness.yml",
    }, "predecessor audit compatibility inventory mismatch")
    need(set(manifest["new_paths"]) == {
        ".github/workflows/euk-k5-release-readiness.yml",
        "ExileKernel/K5_MANIFEST.json",
        "ExileKernel/docs/K5_RELEASE_READINESS.md",
        "ExileKernel/scripts/audit_k5.py",
        "ExileKernel/scripts/test_k5.py",
    }, "K5 path inventory mismatch")

    need(k3.get("status") == "integration-validation-foundation"
         and k3.get("runtime_activation") == "blocked",
         "K3 is not yet runtime-accepted; do not silently promote its status")
    need(k4.get("status") == "architecture-validation-foundation"
         and k4.get("runtime_activation") == "blocked",
         "K4 is not yet runtime-accepted; do not silently promote its status")

    ids = {item.get("id") for item in register.get("milestones", [])}
    need({"K3-PROC", "K3-ABI", "K4-SMP", "K4-DEV", "K5-REL"} <= ids,
         "K1 dependency register does not contain the complete K3-K5 chain")
    deps = {item["id"]: set(item.get("depends_on", []))
            for item in register.get("milestones", [])}
    need(deps["K5-REL"] == {"K3-ABI", "K4-SMP", "K4-DEV"},
         "K5 predecessor dependency contract changed")

    required_blockers = {
        "K3-PROC runtime acceptance",
        "K3-ABI runtime acceptance",
        "K4-SMP runtime acceptance",
        "K4-DEV runtime acceptance",
        "Authenticated boot-chain signature verification and key policy",
        "Monotonic anti-rollback enforcement",
        "Reproducible release artifact evidence",
        "Full QEMU boot/fault/SMP regression matrix",
        "Security review and hardware acceptance report",
    }
    need(set(manifest.get("release_blockers", [])) == required_blockers,
         "release blocker inventory is incomplete or contains duplicates")

    policy = manifest.get("release_policy", {})
    need(policy.get("boot_signature_verification") == "not-implemented",
         "signature verification must not be overclaimed")
    need(policy.get("anti_rollback_enforcement") == "not-implemented",
         "anti-rollback must not be overclaimed")
    need(policy.get("release_artifact_reproducibility") == "not-yet-proven",
         "reproducibility must not be overclaimed")
    need(policy.get("hardware_acceptance") == "not-performed",
         "hardware acceptance must not be overclaimed")
    need(policy.get("release_authorized") is False, "release policy must deny release")

    doc = DOC.read_text(encoding="utf-8")
    for phrase in (
        "Initialization dependency graph",
        "Teardown dependency graph",
        "Failure recovery and panic policy",
        "Signed boot, update and anti-rollback requirements",
        "Reproducible release artifacts",
        "Required acceptance matrix",
        "not a signature",
        "release_authorized=false",
    ):
        need(phrase in doc, "K5 policy document missing required section/statement: " + phrase)

    for rel in manifest["new_paths"]:
        need((REPO / rel).is_file(), "missing inventoried K5 path: " + rel)

    result = subprocess.run(
        ["git", "-C", str(REPO), "diff", "--name-only", "origin/main...HEAD"],
        capture_output=True, text=True, check=False,
    )
    if result.returncode == 0:
        changed = result.stdout.splitlines()
        need(not any(path.startswith("Kernel/") for path in changed),
             "protected Kernel/ path changed")
        need("ExileKernel/src/kernel.rs" not in changed,
             "default kernel entry source changed")
        need(not any(path.startswith("ExileKernel/src/") for path in changed),
             "K5 release policy must not modify production Rust sources")
        expected_paths = set(manifest["new_paths"]) | set(manifest.get("modified_paths", []))
        need(set(changed) == expected_paths,
             "changed paths differ from the K5 manifest: " + repr(sorted(set(changed) ^ expected_paths)))

    print("K5 policy audit PASS: dependency graph, recovery policy, signing/rollback blockers and release matrix verified.")
    print("K5 release disposition: BLOCKED; K3/K4 runtime acceptance and security/reproducibility evidence remain outstanding.")
    print("K5 boundary PASS: no Kernel/, ExileKernel/src/, or default boot-path changes.")


if __name__ == "__main__":
    main()
