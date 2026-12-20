#!/usr/bin/env python3
"""K7 fail-closed certification inventory audit.

This tool validates evidence declarations and predecessor manifests. It does not
execute tests, authenticate images, or convert QEMU evidence into hardware evidence.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
MANIFESTS = {
    "K2-MEM": ("K2_MEMORY_MANIFEST.json", "K2-MEM"),
    "K2-TRAP-SCHED": ("K2_RUNTIME_MANIFEST.json", "K2-TRAP+K2-SCHED"),
    "K3": ("K3_MANIFEST.json", "K3-USER-EXECUTION"),
    "K4": ("K4_MANIFEST.json", "K4-HARDWARE-AND-MULTICORE"),
    "K-SERVICE": ("K_SERVICE_MANIFEST.json", "K-SERVICE"),
    "K5": ("K5_MANIFEST.json", "K5-REL"),
    "K6": ("K6_MANIFEST.json", "K6-FINAL-KERNEL-INTEGRATION"),
}
EVIDENCE_CATEGORIES = (
    "host_tests", "python_tests", "no_std_build", "static_audits",
    "abi_verification", "dependency_architecture_audits", "qemu_pc",
    "qemu_q35", "smp_stress", "fault_injection", "ipc_capability_security",
    "service_supervision", "secure_boot_recovery", "reproducible_artifacts",
    "physical_hardware", "security_review",
)


def load_json(path: Path) -> dict[str, Any]:
    if not path.is_file():
        raise ValueError(f"missing required manifest: {path.relative_to(REPO)}")
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise ValueError(f"invalid JSON in {path.relative_to(REPO)}: {exc}") from exc
    if not isinstance(value, dict):
        raise ValueError(f"manifest root must be an object: {path.relative_to(REPO)}")
    return value


def evidence_blockers(evidence: dict[str, Any]) -> list[str]:
    """A pass requires both status=passed and a concrete, non-empty artifact reference."""
    blockers: list[str] = []
    for category in EVIDENCE_CATEGORIES:
        item = evidence.get(category)
        if not isinstance(item, dict):
            blockers.append(f"{category}: evidence record missing")
            continue
        status = item.get("status")
        artifact = item.get("artifact")
        if status != "passed" or not isinstance(artifact, str) or not artifact.strip():
            blockers.append(f"{category}: {status or 'unknown'} (artifact not accepted)")
    return blockers


def predecessor_blockers(ms: dict[str, dict[str, Any]]) -> list[str]:
    blockers: list[str] = []
    k2mem = ms["K2-MEM"]
    k2runtime = ms["K2-TRAP-SCHED"]
    k3 = ms["K3"]
    k4 = ms["K4"]
    service = ms["K-SERVICE"]
    k5 = ms["K5"]
    k6 = ms["K6"]

    if "full-K2-lifecycle-pending" in str(k2mem.get("status", "")) or "pending" in json.dumps(k2mem.get("validation", {})).lower():
        blockers.append("K2-MEM: current-main full lifecycle rerun/evidence is not uniformly accepted")
    if "pending" in json.dumps(k2runtime.get("validation", {})).lower():
        blockers.append("K2-TRAP-SCHED: current-main pc/q35 runtime acceptance remains pending")
    if k3.get("status") != "runtime-accepted" or k3.get("exit_evidence_not_yet_met"):
        blockers.append("K3: manifest records outstanding runtime exit evidence")
    if k4.get("runtime_activation") == "blocked" or k4.get("physical_hardware_passed") is not True:
        blockers.append("K4: cross-CPU/device and physical-hardware acceptance is incomplete")
    if service.get("blockers") or service.get("exit_criteria_not_met"):
        blockers.append("K-SERVICE: independent service/runtime supervision exit criteria remain")
    policy = k5.get("release_policy", {})
    if (k5.get("release_authorized") is not True
            or policy.get("boot_signature_verification") != "implemented"
            or policy.get("anti_rollback_enforcement") != "implemented"):
        blockers.append("K5: production cryptographic trust and durable anti-rollback are not accepted")
    pred = k6.get("predecessor_acceptance", {})
    if k6.get("activation_authorized") is not True or any(
        pred.get(name, {}).get("accepted") is not True
        for name in ("K3", "K4", "K-SERVICE", "K5")
    ):
        blockers.append("K6: integration gate denies activation because predecessors are unaccepted")
    return blockers


def audit(root: Path = ROOT) -> tuple[list[str], dict[str, dict[str, Any]]]:
    manifests: dict[str, dict[str, Any]] = {}
    for key, (filename, milestone) in MANIFESTS.items():
        value = load_json(root / filename)
        if value.get("milestone") != milestone:
            raise ValueError(f"{filename}: expected milestone {milestone!r}")
        manifests[key] = value

    k7 = load_json(root / "K7_MANIFEST.json")
    if k7.get("milestone") != "K7-VERIFICATION-CERTIFICATION":
        raise ValueError("K7_MANIFEST.json: wrong milestone")
    if k7.get("baseline_commit") != "728e4b22a50b68f735fb302168a53c591e40f416":
        raise ValueError("K7 baseline must match the inspected main commit")
    for field in ("release_authorized", "activation_authorized",
                  "default_boot_path_changed", "kernel_directory_changed"):
        if k7.get(field) is not False:
            raise ValueError(f"K7 policy violation: {field} must remain false")

    evidence = k7.get("evidence")
    if not isinstance(evidence, dict):
        raise ValueError("K7 evidence must be an object")
    blockers = predecessor_blockers(manifests)
    blockers.extend(evidence_blockers(evidence))
    return blockers, manifests


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--require-release", action="store_true",
                        help="return non-zero unless every predecessor and evidence category is accepted")
    args = parser.parse_args()
    try:
        blockers, _ = audit()
    except ValueError as exc:
        print(f"K7 AUDIT FAILED: {exc}")
        return 2
    if blockers:
        print(f"K7 INVENTORY AUDIT: PASS ({len(blockers)} explicit blockers retained)")
        print("K7 CERTIFICATION: BLOCKED")
        for blocker in blockers:
            print(f"- {blocker}")
        return 2 if args.require_release else 0
    print("K7 INVENTORY AUDIT: PASS")
    if args.require_release:
        print("K7 CERTIFICATION: eligible for independent review; release is not auto-authorized")
    else:
        print("K7 CERTIFICATION: evidence inventory complete; authorization still requires owner approval")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
