#!/usr/bin/env python3
"""Safely apply the J4 overlay to an exact, clean local checkout."""
from pathlib import Path
import argparse, hashlib, json, shutil, subprocess
PACKAGE = Path(__file__).resolve().parents[2]
MANIFEST = PACKAGE / "ExileKernel/J4_MANIFEST.json"
BASELINE = "6a1c3cd381016ce32fa42a4c6ee10e04f72c9202"
BRANCH = "delivery/euk-j4-interrupt-controller-abstraction-2026-12-12"
EXPECTED = {
    "ExileKernel/src/kernel.rs": "ebdd8d50c21b16b3175a0d035a61c233e395c5fb",
    "ExileKernel/scripts/build.py": "709e01b8c781b493c465b9b2801f002f79a74b9c",
    "ExileKernel/scripts/test_i1_integration.py": "3d05b4ea24b4fe77b388b0a1edbdcfd8f01eefe4",
    "ExileKernel/I1_MANIFEST.json": "1a21465d2aedb01ac72fbd1cdaee4a839fa6a4f6",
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
    if set(manifest["installed_files"]) | {"ExileKernel/J4_MANIFEST.json"} != set(manifest["new_paths"]):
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
    kernel_path = repo / "ExileKernel/src/kernel.rs"
    kernel_text = kernel_path.read_text(encoding="utf-8")
    kernel_anchor = "#[cfg(euk_j3)]\n#[allow(dead_code)]\nmod j3;"
    if kernel_text.count(kernel_anchor) != 1:
        raise SystemExit("Unexpected kernel J3 anchor; refusing patch")
    patched_kernel = kernel_text.replace(
        kernel_anchor,
        kernel_anchor + "\n// J4 routing preparation is opt-in; no controller is programmed and boot never invokes it.\n#[cfg(euk_j4)]\n#[allow(dead_code)]\nmod j4;",
        1,
    )
    build_path = repo / "ExileKernel/scripts/build.py"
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
    i1_test_path = repo / "ExileKernel/scripts/test_i1_integration.py"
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
    i1_manifest_path = repo / "ExileKernel/I1_MANIFEST.json"
    i1_manifest = json.loads(i1_manifest_path.read_text(encoding="utf-8"))
    i1_manifest["files"]["ExileKernel/scripts/test_i1_integration.py"] = {
        "bytes": len(patched_i1_test.encode("utf-8")),
        "sha256": hashlib.sha256(patched_i1_test.encode("utf-8")).hexdigest(),
    }
    patched_i1_manifest = json.dumps(i1_manifest, indent=4) + "\n"
    # Copy only manifest-listed new paths. Never stage, commit, push, open a PR, or merge.
    for rel in manifest["new_paths"]:
        source, target = PACKAGE / rel, repo / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
    kernel_path.write_text(patched_kernel, encoding="utf-8")
    build_path.write_text(patched_build, encoding="utf-8")
    i1_test_path.write_text(patched_i1_test, encoding="utf-8")
    i1_manifest_path.write_text(patched_i1_manifest, encoding="utf-8")
    print("J4 overlay applied. No files were staged or committed. Run audit_j4.py, test_j4.py and test_j4_integration.py.")

if __name__ == "__main__":
    main()
