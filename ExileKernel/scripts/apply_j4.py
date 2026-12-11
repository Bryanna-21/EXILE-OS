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

    # Copy only manifest-listed new paths. Never stage, commit, push, open a PR, or merge.
    for rel in manifest["new_paths"]:
        source, target = PACKAGE / rel, repo / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
    kernel_path.write_text(patched_kernel, encoding="utf-8")
    build_path.write_text(patched_build, encoding="utf-8")
    print("J4 overlay applied. No files were staged or committed. Run audit_j4.py, test_j4.py and test_j4_integration.py.")

if __name__ == "__main__":
    main()
