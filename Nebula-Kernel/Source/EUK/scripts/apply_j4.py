#!/usr/bin/env python3
"""Safely apply the J4 overlay to an exact, clean local checkout."""
from pathlib import Path
import argparse, hashlib, json, shutil, subprocess
PACKAGE = Path(__file__).resolve().parents[2]
MANIFEST = PACKAGE / "Nebula-Kernel/Source/EUK/J4_MANIFEST.json"
BASELINE = "6a1c3cd381016ce32fa42a4c6ee10e04f72c9202"
BRANCH = "delivery/euk-j4-interrupt-controller-abstraction-2026-12-12"
EXPECTED = {
    "Nebula-Kernel/Source/EUK/src/kernel.rs": "ebdd8d50c21b16b3175a0d035a61c233e395c5fb",
    "Nebula-Kernel/Source/EUK/scripts/build.py": "709e01b8c781b493c465b9b2801f002f79a74b9c",
    "Nebula-Kernel/Source/EUK/scripts/test_i1_integration.py": "3d05b4ea24b4fe77b388b0a1edbdcfd8f01eefe4",
    "Nebula-Kernel/Source/EUK/I1_MANIFEST.json": "1a21465d2aedb01ac72fbd1cdaee4a839fa6a4f6",
    "Nebula-Kernel/Source/EUK/scripts/audit_j2.py": "6ef73c08197fb9a49e62b100fac63193dc5310a3",
    "Nebula-Kernel/Source/EUK/scripts/audit_j1.py": "c53c1858cb8429ee86404aeea76d8a2a2c353993",
    "Nebula-Kernel/Source/EUK/J2_MANIFEST.json": "9f5f56bf81620b7cd26455cab8e3c81047e33bcb",
    "Nebula-Kernel/Source/EUK/scripts/audit_j3.py": "6128d4cd9175ed071c08d040df5b993a86253cd1",
    "Nebula-Kernel/Source/EUK/J3_MANIFEST.json": "5a536ddf013ce19d7e19b3bac9c220c12bd46c14",
}

def git(repo, *args):
    return subprocess.run(["git", "-C", str(repo), *args], check=True,
                          capture_output=True, text=True).stdout.strip()

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--repo", required=True)
    args = parser.parse_args()
    repo = Path(args.repo).resolve()
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    if manifest["base_commit"] != BASELINE or manifest["target_branch"] != BRANCH:
        raise SystemExit("Package baseline/branch metadata mismatch")
    if set(manifest["installed_files"]) | {"Nebula-Kernel/Source/EUK/J4_MANIFEST.json"} != set(manifest["new_paths"]):
        raise SystemExit("Manifest file inventory is inconsistent")
    if git(repo, "rev-parse", "HEAD") != BASELINE:
        raise SystemExit("Checkout must be exactly the verified J4 baseline")
    if git(repo, "branch", "--show-current") != BRANCH:
        raise SystemExit("Create/check out the dedicated J4 branch first")
    if git(repo, "status", "--porcelain"):
        raise SystemExit("Worktree is not clean; preserve existing work and retry from a clean checkout")
    for rel, blob in EXPECTED.items():
        if git(repo, "rev-parse", f"{BASELINE}:{rel}") != blob:
            raise SystemExit("Baseline blob mismatch: " + rel)
    for rel, meta in manifest["installed_files"].items():
        source = PACKAGE / rel
        if not source.is_file():
            raise SystemExit("Package file missing: " + rel)
        raw = source.read_bytes()
        if len(raw) != meta["bytes"] or hashlib.sha256(raw).hexdigest() != meta["sha256"]:
            raise SystemExit("Package file integrity mismatch: " + rel)
    for rel in manifest["new_paths"]:
        if (repo / rel).exists():
            raise SystemExit("Refusing to overwrite existing path: " + rel)
    for rel in manifest["modified_paths"]:
        if not (repo / rel).is_file():
            raise SystemExit("Missing expected patch target: " + rel)

    # Validate and prepare both patches in memory before copying any files.
    kernel_path = repo / "Nebula-Kernel/Source/EUK/src/kernel.rs"
    kernel_text = kernel_path.read_text(encoding="utf-8")
    kernel_anchor = "#[cfg(euk_j3)]\n#[allow(dead_code)]\nmod j3;"
    if kernel_text.count(kernel_anchor) != 1:
        raise SystemExit("Unexpected kernel J3 anchor; refusing patch")
    patched_kernel = kernel_text.replace(
        kernel_anchor,
        kernel_anchor + "\n// J4 routing preparation is opt-in; no controller is programmed and boot never invokes it.\n#[cfg(euk_j4)]\n#[allow(dead_code)]\nmod j4;",
        1,
    )
    build_path = repo / "Nebula-Kernel/Source/EUK/scripts/build.py"
    build_text = build_path.read_text(encoding="utf-8")
    arg_anchor = "p.add_argument('--j3', action='store_true', help='J3: compile bounded software interrupt delivery/completion; implies --j2; no hardware activation')"
    dep_anchor = "if a.j3: a.j2 = True  # J3 requires the J2 handler binding lifecycle"
    cfg_anchor = "(['--cfg','euk_j3'] if a.j3 else [])"
    if build_text.count(arg_anchor) != 1 or build_text.count(dep_anchor) != 1 or build_text.count(cfg_anchor) != 1:
        raise SystemExit("Unexpected build.py J3 anchors; refusing patch")
    patched_build = build_text.replace(
        arg_anchor,
        arg_anchor + "\np.add_argument('--j4', action='store_true', help='J4: compile bounded interrupt-controller/source routing preparation; implies --j3; no hardware activation')",
        1,
    )
    patched_build = patched_build.replace(
        dep_anchor,
        "if a.j4: a.j3 = True  # J4 requires J3/J2/J1 ownership and delivery contracts\n" + dep_anchor,
        1,
    )
    patched_build = patched_build.replace(
        cfg_anchor, cfg_anchor + " + (['--cfg','euk_j4'] if a.j4 else [])", 1
    )

    # Keep the I1 predecessor default-image identity regression aligned with J4.
    i1_test_path = repo / "Nebula-Kernel/Source/EUK/scripts/test_i1_integration.py"
    i1_test_text = i1_test_path.read_text(encoding="utf-8")
    old_lines = "# Since the I1 baseline, J1, J2 and J3 each add four cfg-gated kernel module lines."
    new_lines = "# Since the I1 baseline, J1, J2, J3 and J4 each add four cfg-gated kernel module lines."
    old_note = "        # This is a source-line metadata adjustment only; no opt-in cfg is enabled in the default image."
    new_note = "        # J4's cfg-gated module remains dormant, but its four source lines still shift panic metadata.\n" + old_note
    shift_old = 'anchor + "\\n" * 12'
    shift_new = 'anchor + "\\n" * 16'
    if i1_test_text.count(old_lines) != 1 or i1_test_text.count(old_note) != 1 or i1_test_text.count(shift_old) != 1:
        raise SystemExit("Unexpected I1 integration regression anchors; refusing patch")
    patched_i1_test = i1_test_text.replace(old_lines, new_lines, 1).replace(old_note, new_note, 1).replace(shift_old, shift_new, 1)
    i1_manifest_path = repo / "Nebula-Kernel/Source/EUK/I1_MANIFEST.json"
    i1_manifest = json.loads(i1_manifest_path.read_text(encoding="utf-8"))
    i1_manifest["files"]["Nebula-Kernel/Source/EUK/scripts/test_i1_integration.py"] = {
        "bytes": len(patched_i1_test.encode("utf-8")),
        "sha256": hashlib.sha256(patched_i1_test.encode("utf-8")).hexdigest(),
    }
    patched_i1_manifest = json.dumps(i1_manifest, indent=4) + "\n"
    # Admit the explicitly enumerated J4 successor paths in the J1 audit.
    j1_audit_path = repo / "Nebula-Kernel/Source/EUK/scripts/audit_j1.py"
    j1_audit_text = j1_audit_path.read_text(encoding="utf-8")
    j1_tail_old = '"Userland/Services/SystemLog/main.cpp")'
    j1_tail_new = '"Userland/Services/SystemLog/main.cpp",\\n"Nebula-Kernel/Source/EUK/src/j4/","Nebula-Kernel/Source/EUK/docs/J4_","Nebula-Kernel/Source/EUK/J4_MANIFEST.json",\\n"Nebula-Kernel/Source/EUK/scripts/apply_j4.py","Nebula-Kernel/Source/EUK/scripts/audit_j4.py","Nebula-Kernel/Source/EUK/scripts/j4_common.py",\\n"Nebula-Kernel/Source/EUK/scripts/test_j4.py","Nebula-Kernel/Source/EUK/scripts/test_j4_integration.py",".github/workflows/euk-j4.yml")'
    if j1_audit_text.count(j1_tail_old) != 1:
        raise SystemExit("Unexpected J1 audit allowlist anchor; refusing patch")
    patched_j1_audit = j1_audit_text.replace(j1_tail_old, j1_tail_new, 1)
    # Extend the predecessor J2/J3 audits narrowly for the J4 overlay.
    j2_audit_path = repo / "Nebula-Kernel/Source/EUK/scripts/audit_j2.py"
    j2_audit_text = j2_audit_path.read_text(encoding="utf-8")
    j2_before_old = '"Nebula-Kernel/Source/EUK/scripts/test_j3_integration.py",".github/workflows/euk-j3.yml","README_FIRST.txt"'
    j2_before_new = '"Nebula-Kernel/Source/EUK/scripts/test_j3_integration.py",".github/workflows/euk-j3.yml",".github/workflows/j3-format-once.yml","README_FIRST.txt"'
    j2_tail_old = '"SHA256SUMS.txt",".github/workflows/j3-format-once.yml")'
    j2_tail_new = '"SHA256SUMS.txt","Nebula-Kernel/Source/EUK/src/j4/","Nebula-Kernel/Source/EUK/docs/J4_","Nebula-Kernel/Source/EUK/J4_MANIFEST.json",\n"Nebula-Kernel/Source/EUK/scripts/apply_j4.py","Nebula-Kernel/Source/EUK/scripts/audit_j4.py","Nebula-Kernel/Source/EUK/scripts/j4_common.py",\n"Nebula-Kernel/Source/EUK/scripts/test_j4.py","Nebula-Kernel/Source/EUK/scripts/test_j4_integration.py",".github/workflows/euk-j4.yml")'
    if j2_audit_text.count(j2_before_old) != 1 or j2_audit_text.count(j2_tail_old) != 1:
        raise SystemExit("Unexpected J2 audit allowlist anchors; refusing patch")
    patched_j2_audit = j2_audit_text.replace(j2_before_old, j2_before_new, 1).replace(j2_tail_old, j2_tail_new, 1)
    j2_manifest_path = repo / "Nebula-Kernel/Source/EUK/J2_MANIFEST.json"
    j2_manifest = json.loads(j2_manifest_path.read_text(encoding="utf-8"))
    j2_manifest["installed_files"]["Nebula-Kernel/Source/EUK/scripts/audit_j2.py"] = {
        "bytes": len(patched_j2_audit.encode("utf-8")),
        "sha256": hashlib.sha256(patched_j2_audit.encode("utf-8")).hexdigest(),
    }
    patched_j2_manifest = json.dumps(j2_manifest, indent=4) + "\n"
    j3_audit_path = repo / "Nebula-Kernel/Source/EUK/scripts/audit_j3.py"
    j3_audit_text = j3_audit_path.read_text(encoding="utf-8")
    j3_allowed_old = '"Nebula-Kernel/Source/EUK/J2_MANIFEST.json", "Nebula-Kernel/Source/EUK/I1_MANIFEST.json",\n)'
    j3_allowed_new = '"Nebula-Kernel/Source/EUK/J2_MANIFEST.json", "Nebula-Kernel/Source/EUK/I1_MANIFEST.json",\n    "Nebula-Kernel/Source/EUK/src/j4/", "Nebula-Kernel/Source/EUK/docs/J4_", "Nebula-Kernel/Source/EUK/J4_MANIFEST.json",\n    "Nebula-Kernel/Source/EUK/scripts/apply_j4.py", "Nebula-Kernel/Source/EUK/scripts/audit_j4.py",\n    "Nebula-Kernel/Source/EUK/scripts/j4_common.py", "Nebula-Kernel/Source/EUK/scripts/test_j4.py",\n    "Nebula-Kernel/Source/EUK/scripts/test_j4_integration.py", ".github/workflows/euk-j4.yml",\n)'
    if j3_audit_text.count(j3_allowed_old) != 1:
        raise SystemExit("Unexpected J3 audit allowlist anchor; refusing patch")
    patched_j3_audit = j3_audit_text.replace(j3_allowed_old, j3_allowed_new, 1)
    j3_hash_old = """    for rel, meta in applied.items():
        path = REPO / rel"""
    j3_hash_new = """    successor_manifest_path = ROOT / "J4_MANIFEST.json"
    successor_modified = {}
    if successor_manifest_path.is_file():
        successor_modified = json.loads(successor_manifest_path.read_text(encoding="utf-8")).get("modified_files", {})
    for rel, meta in applied.items():
        # A verified J4 successor owns current hashes for shared integration files.
        meta = successor_modified.get(rel, meta)
        path = REPO / rel"""
    if patched_j3_audit.count(j3_hash_old) != 1:
        raise SystemExit("Unexpected J3 modified-file hash anchor; refusing patch")
    patched_j3_audit = patched_j3_audit.replace(j3_hash_old, j3_hash_new, 1)
    j3_manifest_path = repo / "Nebula-Kernel/Source/EUK/J3_MANIFEST.json"
    j3_manifest = json.loads(j3_manifest_path.read_text(encoding="utf-8"))
    j3_manifest["installed_files"]["Nebula-Kernel/Source/EUK/scripts/audit_j3.py"] = {
        "bytes": len(patched_j3_audit.encode("utf-8")),
        "sha256": hashlib.sha256(patched_j3_audit.encode("utf-8")).hexdigest(),
    }
    patched_j3_manifest = json.dumps(j3_manifest, indent=4) + "\n"
    # Copy only manifest-listed new paths. Never stage, commit, push, open a PR, or merge.
    for rel in manifest["new_paths"]:
        source, target = PACKAGE / rel, repo / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
    kernel_path.write_text(patched_kernel, encoding="utf-8")
    build_path.write_text(patched_build, encoding="utf-8")
    i1_test_path.write_text(patched_i1_test, encoding="utf-8")
    i1_manifest_path.write_text(patched_i1_manifest, encoding="utf-8")
    j1_audit_path.write_text(patched_j1_audit, encoding="utf-8")
    j2_audit_path.write_text(patched_j2_audit, encoding="utf-8")
    j2_manifest_path.write_text(patched_j2_manifest, encoding="utf-8")
    j3_audit_path.write_text(patched_j3_audit, encoding="utf-8")
    j3_manifest_path.write_text(patched_j3_manifest, encoding="utf-8")
    print("J4 overlay applied. No files were staged or committed. Run audit_j4.py, test_j4.py and test_j4_integration.py.")

if __name__ == "__main__":
    main()
