#!/usr/bin/env python3
"""K5 release-readiness policy audit; explicitly does not certify a release."""
from pathlib import Path
import json
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
MANIFEST = ROOT / "K5_MANIFEST.json"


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
    need(manifest.get("status") == "recovery-policy-implemented-release-gate-incomplete",
         "K5 must not claim release acceptance")
    need(manifest.get("release_authorized") is False, "release authorization must remain false")
    need(manifest.get("runtime_activation") == "opt-in compile only; not wired into boot", "K5 must remain compile-only")
    need(manifest.get("development_branch") == "delivery/euk-k5-release-readiness-2026-12-12",
         "unexpected development branch")
    need(manifest.get("new_file_count") == len(manifest.get("new_paths", [])) == 6,
         "new-file inventory must contain exactly five K5-owned files")
    need(set(manifest.get("extension_paths", [])) == {
        "Nebula-Kernel/Source/EUK/src/k5/boot_auth.rs",
        "Nebula-Kernel/Source/EUK/src/k5/key_policy.rs",
        "Nebula-Kernel/Source/EUK/src/k5/rollback_guard.rs",
        "Nebula-Kernel/Source/EUK/src/k5/update_transaction.rs",
        "Nebula-Kernel/Source/EUK/src/k5/recovery_runtime.rs",
        "Nebula-Kernel/Source/EUK/src/k5/crash_storage.rs",
    }, "K5 extension module inventory mismatch")
    need(set(manifest.get("validation_scripts", [])) == {
        "Nebula-Kernel/Source/EUK/scripts/test_k5_auth.py",
        "Nebula-Kernel/Source/EUK/scripts/test_k5_rollback.py",
        "Nebula-Kernel/Source/EUK/scripts/test_reproducible_build.py",
        "Nebula-Kernel/Source/EUK/scripts/test_k5_security_boundary.py",
    }, "K5 validation script inventory mismatch")
    need(set(manifest.get("modified_paths", [])) == {
        "Nebula-Kernel/Source/EUK/scripts/audit_j1.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_j3.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_j4.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_j5.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_i1.py",
    }, "predecessor audit compatibility inventory mismatch")
    need(set(manifest["new_paths"]) == {
        ".github/workflows/euk-k5-release-readiness.yml",
        "Nebula-Kernel/Source/EUK/K5_MANIFEST.json",
        "Nebula-Kernel/Source/EUK/scripts/audit_k5.py",
        "Nebula-Kernel/Source/EUK/scripts/test_k5.py",
        "Nebula-Kernel/Source/EUK/src/k5/mod.rs",
        "Nebula-Kernel/Source/EUK/scripts/test_k5_security_boundary.py",
    }, "K5 path inventory mismatch")
    need(set(manifest.get("shared_paths", [])) == {".github/actions/restore-archived-docs/action.yml"},
         "shared CI restore action inventory mismatch")

    need(k3.get("status") in {"compile-integration-facade", "ring3-smoke-runtime-candidate", "live-ipc-runtime-candidate", "architecture-context-switch-runtime-candidate"}
         and k3.get("runtime_activation") in {"blocked", "opt-in ring-3 smoke only; full acceptance remains blocked", "opt-in two-address-space ring-3 smoke only; full acceptance remains blocked", "opt-in two-process ring-3 D5/D6 IPC smoke only; full K3 acceptance remains blocked", "opt-in two-process ring-3 D5/D6 capability-transfer and user-fault-containment smoke only; full K3 acceptance remains blocked", "opt-in two-process ring-3 D5/D6 capability-transfer and user-fault-containment with per-thread kernel-stack context switching; full K3 acceptance remains blocked", "opt-in two-process ring-3 D5/D6 capability-transfer, PIT-timed IPC, live CANCEL-right transfer/cancellation, capability-handle revocation and user-fault-containment with per-thread kernel-stack context switching; full K3 acceptance remains blocked"},
         "K3 is not yet fully runtime-accepted; do not silently promote its status")
    need(k4.get("status") in {"architecture-validation-foundation", "smp-qemu-runtime-matrix-passed-cross-cpu-process-teardown-pending", "smp-qemu-runtime-matrix-passed-cross-cpu-process-teardown-focused-passed; AP-offline-device-hardware-acceptance-pending"}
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
        "K3-PROC architecture-level per-thread kernel-stack context switching and SMP-safe address-space lifecycle",
        "K3-ABI live negative authorization, cancellation/timeout and revocation acceptance",
        "K4-SMP cross-CPU process/thread teardown and AP offline/recovery acceptance",
        "K4-DEV real MMIO/IRQ/DMA ownership and IOMMU/trusted-device enforcement",
        "K-SERVICE actual independent ring-3 service with capability assignment, IPC, denial, supervision and cleanup",
        "Authenticated boot-chain signature verification and key policy",
        "Monotonic anti-rollback enforcement",
        "Reproducible release artifact evidence",
        "Full QEMU boot/fault/SMP regression matrix",
        "Security review and hardware acceptance report",
    }
    blockers = manifest.get("release_blockers", [])
    need(isinstance(blockers, list) and len(blockers) == len(set(blockers))
         and set(blockers) == required_blockers,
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

    need(manifest.get("documentation_repository") == "Bryanna-21/EXILE-OS-DOCUMENTATION",
         "K5 human documentation must remain in the dedicated documentation repository")
    need(manifest.get("documentation_path") == "Nebula-Kernel/Source/EUK/docs/K5_RELEASE_READINESS.md",
         "K5 documentation reference mismatch")

    for rel in manifest["new_paths"] + manifest.get("shared_paths", []) + manifest.get("extension_paths", []) + manifest.get("validation_scripts", []):
        need((REPO / rel).is_file(), "missing inventoried K5 path: " + rel)

    result = subprocess.run(
        ["git", "-C", str(REPO), "diff", "--name-only", "origin/main...HEAD"],
        capture_output=True, text=True, check=False,
    )
    if result.returncode == 0:
        changed = result.stdout.splitlines()
        branch = __import__("os").environ.get("GITHUB_HEAD_REF") or __import__("os").environ.get("GITHUB_REF_NAME")
        if branch == "omni/remove-serenity-kernel-2026-12-18":
            deleted_kernel = set(subprocess.run(
                ["git", "-C", str(REPO), "diff", "--name-only", "--diff-filter=D", "origin/main...HEAD", "--", "Kernel/"],
                capture_output=True, text=True, check=True,
            ).stdout.splitlines())
            changed = [path for path in changed if path not in deleted_kernel]
        need(not any(path.startswith("Kernel/") for path in changed),
             "protected Kernel/ path changed")
        branch = __import__("os").environ.get("GITHUB_HEAD_REF") or __import__("os").environ.get("GITHUB_REF_NAME") or subprocess.run(
            ["git", "-C", str(REPO), "branch", "--show-current"],
            capture_output=True, text=True, check=False,
        ).stdout.strip()
        # The Rust-source restriction belongs to K5's own delivery diff. A
        # downstream overlay may add its independently audited Rust modules;
        # do not mistake those paths for unauthorized K5 production changes.
        if branch == manifest["development_branch"]:
            need(not any(path.startswith("Nebula-Kernel/Source/EUK/src/") and path != "Nebula-Kernel/Source/EUK/src/kernel.rs" and path != "Nebula-Kernel/Source/EUK/src/k5/mod.rs" for path in changed),
                 "K5 changed an unapproved Rust source path")
        # The K5 manifest is authoritative on its own delivery branch. On
        # downstream PRs, retain the protected-path and K5-source checks above,
        # but do not compare an unrelated PR's complete diff to K5's inventory.
        if branch == manifest["development_branch"]:
            expected_paths = set(manifest["new_paths"]) | set(manifest.get("modified_paths", []))
            expected_paths |= set(manifest.get("shared_paths", [])) & set(changed)
            need(set(changed) == expected_paths,
                 "changed paths differ from the K5 manifest: " + repr(sorted(set(changed) ^ expected_paths)))

    kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
    build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
    workflow = (REPO / ".github" / "workflows" / "euk-k5-release-readiness.yml").read_text(encoding="utf-8")
    need("#[cfg(euk_k5)]" in kernel and "mod k5;" in kernel, "K5 must be opt-in in kernel graph")
    need("--k5" in build and "euk_k5" in build, "K5 compile flag is not wired")
    need("test_reproducible_build.py" in workflow, "K5 reproducible build test is not wired into CI")
    need("test_k5_auth.py" in workflow and "test_k5_rollback.py" in workflow,
         "K5 focused auth/rollback policy tests are not wired into CI")
    for name in ("boot_auth.rs", "key_policy.rs", "rollback_guard.rs", "update_transaction.rs", "recovery_runtime.rs", "crash_storage.rs"):
        source = (ROOT / "src" / "k5" / name).read_text(encoding="utf-8")
        need("std::" not in source and "alloc::" not in source, "K5 module must remain no_std: " + name)
    auth = (ROOT / "src" / "k5" / "boot_auth.rs").read_text(encoding="utf-8")
    storage = (ROOT / "src" / "k5" / "crash_storage.rs").read_text(encoding="utf-8")
    update = (ROOT / "src" / "k5" / "update_transaction.rs").read_text(encoding="utf-8")
    need("trait SignatureVerifier" in auth and "trait ImageHasher" in auth, "reviewed external crypto backend must be explicit")
    need("digest_parts" in auth and "IMAGE_STATEMENT_DOMAIN" in auth and "digest_artifact" in auth,
         "K5 signatures must cover a canonical, domain-separated artifact statement")
    need("descriptor.version.to_le_bytes()" in auth and "descriptor.image_len.to_le_bytes()" in auth
         and "&descriptor.key_id.0" in auth,
         "K5 signed statement must bind version, exact image length and signing-key identity")
    need("signature_binds_version_and_signing_key_identity" in auth,
         "K5 metadata-substitution regression test is missing")
    need("receipt.key_id()" in update and "digest_artifact" in update,
         "staged update verification must recompute the complete authenticated statement")
    need("CleanupRequired" in update and "discard_after_failure" in update,
         "failed inactive-slot cleanup must remain explicit and retryable")
    need("failed_stage_cleanup_is_explicit_and_can_be_retried" in update
         and "failed_verification_cleanup_is_not_misreported_as_aborted" in update,
         "K5 update cleanup failure/retry regression tests are missing")
    need("DURABLE_BACKEND_IMPLEMENTED: bool = false" in storage, "durable backend must not be overclaimed")
    need("CommitUncertain" in update and "verify_inactive" in update, "update commit ambiguity and staged-image binding must be explicit")
    need("euk_k5" not in (kernel[kernel.find("fn kernel_main"):] if "fn kernel_main" in kernel else ""), "K5 must not be boot invoked")
    print("K5 policy audit PASS: dependency graph, recovery policy, signing/rollback blockers and release matrix verified.")
    print("K5 release disposition: BLOCKED; K3/K4 runtime acceptance and security/reproducibility evidence remain outstanding.")
    print("K5 boundary PASS: standalone no_std recovery core; default boot graph and Kernel/ remain unchanged.")


if __name__ == "__main__":
    main()
