
#!/usr/bin/env python3
"""Apply J3 to the exact verified main baseline. Never commits, pushes, opens PRs or merges."""
from pathlib import Path
import argparse, hashlib, json, shutil, subprocess, sys

BASELINE = "41f3e5d72410ff125b400ba347de4e73333696f5"
BRANCH = "delivery/euk-j3-interrupt-delivery-2026-12-11"
MODIFIED_BLOBS = {
    "Nebula-Kernel/Source/EUK/src/kernel.rs": "638ba9a8953cd8d9af56ed6b0a0e53bb1b00744d",
    "Nebula-Kernel/Source/EUK/scripts/build.py": "28bd034b76b796d83557f78b8ee020285c9a6785",
    "Nebula-Kernel/Source/EUK/src/j2/handle.rs": "b1b8373b48dda473fe40aded463186cab194d7b9",
}
KERNEL_OLD = (
    "#[cfg(euk_j2)]\n"
    "#[allow(dead_code)]\n"
    "mod j2;\n"
)
KERNEL_NEW = KERNEL_OLD + (
    "// J3 interrupt delivery/completion coordinator; dormant unless --j3 is explicit.\n"
    "#[cfg(euk_j3)]\n"
    "#[allow(dead_code)]\n"
    "mod j3;\n"
)
BUILD_ARG_OLD = (
    "p.add_argument('--j2', action='store_true', help='J2: bind J1 interrupt leases to the existing IRQ handler table; implies --j1; no hardware activation')\n"
)
BUILD_ARG_NEW = BUILD_ARG_OLD + (
    "p.add_argument('--j3', action='store_true', help='J3: compile bounded software interrupt delivery/completion; implies --j2; no hardware activation')\n"
)
BUILD_DEP_OLD = "if a.j2: a.j1 = True  # J2 requires J1 lease ownership and the existing IRQ table\n"
BUILD_DEP_NEW = "if a.j3: a.j2 = True  # J3 requires the J2 handler binding lifecycle\n" + BUILD_DEP_OLD
BUILD_CFG_OLD = "(['--cfg','euk_j2'] if a.j2 else []) +"
BUILD_CFG_NEW = BUILD_CFG_OLD + " (['--cfg','euk_j3'] if a.j3 else []) +"

def run(repo, *args):
    return subprocess.run(["git", "-C", str(repo), *args], check=True,
                          capture_output=True, text=True).stdout.strip()

def replace_once(text, old, new, label):
    count = text.count(old)
    if count != 1:
        raise SystemExit(f"refusing ambiguous/missing {label} patch context (matches={count})")
    return text.replace(old, new, 1)

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--repo", required=True, help="clean EXILE-OS checkout at the exact verified baseline")
    args = parser.parse_args()
    stage = Path(__file__).resolve().parents[2]
    repo = Path(args.repo).resolve()
    if not (repo / ".git").exists():
        raise SystemExit("target is not a Git worktree")
    if run(repo, "rev-parse", "HEAD") != BASELINE:
        raise SystemExit("wrong HEAD; expected exact verified main baseline")
    try:
        remote_main = run(repo, "rev-parse", "origin/main")
    except subprocess.CalledProcessError:
        raise SystemExit("origin/main is unavailable; fetch the repository before applying")
    if remote_main != BASELINE:
        raise SystemExit("origin/main moved; this package must not be applied to a different baseline")
    if run(repo, "branch", "--show-current") != BRANCH:
        raise SystemExit(f"create local branch {BRANCH} from origin/main first")
    if run(repo, "status", "--porcelain"):
        raise SystemExit("target worktree must be clean before applying")

    manifest_path = stage / "ExileKernel" / "J3_MANIFEST.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if manifest.get("base_commit") != BASELINE or manifest.get("target_branch") != BRANCH:
        raise SystemExit("package manifest baseline/branch mismatch")
    if set(manifest.get("modified_files", {})) != set(MODIFIED_BLOBS):
        raise SystemExit("modified-file inventory mismatch")
    if set(manifest.get("installed_files", {})) | {"Nebula-Kernel/Source/EUK/J3_MANIFEST.json"} != set(manifest.get("new_paths", [])):
        raise SystemExit("new-file inventory mismatch")

    # Verify exact Git blob preconditions before reading or preparing any changes.
    for rel, expected in MODIFIED_BLOBS.items():
        if manifest["modified_files"][rel].get("baseline_blob_sha") != expected:
            raise SystemExit(f"manifest baseline blob mismatch: {rel}")
        if run(repo, "rev-parse", f"HEAD:{rel}") != expected:
            raise SystemExit(f"baseline blob mismatch: {rel}")

    payload = manifest["installed_files"]
    declared_ops = {
        "Nebula-Kernel/Source/EUK/src/kernel.rs": [{"kind": "replace_once", "label": "kernel cfg", "old": KERNEL_OLD, "new": KERNEL_NEW}],
        "Nebula-Kernel/Source/EUK/scripts/build.py": [
            {"kind": "replace_once", "label": "build option", "old": BUILD_ARG_OLD, "new": BUILD_ARG_NEW},
            {"kind": "replace_once", "label": "build dependency", "old": BUILD_DEP_OLD, "new": BUILD_DEP_NEW},
            {"kind": "replace_once", "label": "build cfg", "old": BUILD_CFG_OLD, "new": BUILD_CFG_NEW},
        ],
    }
    for rel, operations in declared_ops.items():
        encoded = json.dumps(operations, sort_keys=True, separators=(",", ":")).encode("utf-8")
        meta = manifest["modified_files"][rel]
        if len(encoded) != meta["patch_bytes"] or hashlib.sha256(encoded).hexdigest() != meta["patch_sha256"]:
            raise SystemExit(f"declared patch digest mismatch: {rel}")
    prepared = {}
    for rel, meta in payload.items():
        src = stage / rel
        if not src.is_file():
            raise SystemExit(f"package payload missing: {rel}")
        raw = src.read_bytes()
        if len(raw) != meta["bytes"] or hashlib.sha256(raw).hexdigest() != meta["sha256"]:
            raise SystemExit(f"package payload hash mismatch: {rel}")
        dst = repo / rel
        if dst.exists():
            raise SystemExit(f"refusing to overwrite existing path: {rel}")
        prepared[rel] = raw

    manifest_rel = "Nebula-Kernel/Source/EUK/J3_MANIFEST.json"
    manifest_dst = repo / manifest_rel
    if manifest_dst.exists():
        raise SystemExit("refusing to overwrite existing J3_MANIFEST.json")

    # Prepare the two text patches in memory; no file is written until every precondition passes.
    kernel_path = repo / "Nebula-Kernel/Source/EUK/src/kernel.rs"
    build_path = repo / "Nebula-Kernel/Source/EUK/scripts/build.py"
    kernel_text = kernel_path.read_text(encoding="utf-8")
    build_text = build_path.read_text(encoding="utf-8")
    kernel_text = replace_once(kernel_text, KERNEL_OLD, KERNEL_NEW, "kernel cfg")
    build_text = replace_once(build_text, BUILD_ARG_OLD, BUILD_ARG_NEW, "build option")
    build_text = replace_once(build_text, BUILD_DEP_OLD, BUILD_DEP_NEW, "build dependency")
    build_text = replace_once(build_text, BUILD_CFG_OLD, BUILD_CFG_NEW, "build cfg")
    prepared["Nebula-Kernel/Source/EUK/src/kernel.rs"] = kernel_text.encode("utf-8")
    prepared["Nebula-Kernel/Source/EUK/scripts/build.py"] = build_text.encode("utf-8")
    prepared["Nebula-Kernel/Source/EUK/src/j2/handle.rs"] = (stage / "Nebula-Kernel/Source/EUK/src/j2/handle.rs").read_bytes()
    j2_meta = manifest["modified_files"]["Nebula-Kernel/Source/EUK/src/j2/handle.rs"]
    if (len(prepared["Nebula-Kernel/Source/EUK/src/j2/handle.rs"]) != j2_meta["bytes"]
            or hashlib.sha256(prepared["Nebula-Kernel/Source/EUK/src/j2/handle.rs"]).hexdigest() != j2_meta["sha256"]):
        raise SystemExit("J2 handle overlay hash mismatch")

    # Ensure the patch-created content still contains only the intended opt-in additions.
    if "j3::" in kernel_text:
        raise SystemExit("unexpected J3 boot-path invocation in patched kernel")
    if "if a.j3: a.j2 = True" not in build_text:
        raise SystemExit("J3 dependency patch did not apply")

    created, replaced = [], []
    originals = {rel: (repo / rel).read_bytes() for rel in MODIFIED_BLOBS}
    try:
        for rel, raw in prepared.items():
            dst = repo / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            if rel in MODIFIED_BLOBS:
                dst.write_bytes(raw)
                replaced.append(rel)
            else:
                with dst.open("xb") as stream:
                    stream.write(raw)
                created.append(rel)
        manifest["applied_file_hashes"] = {
            rel: {"sha256": hashlib.sha256((repo / rel).read_bytes()).hexdigest(),
                  "bytes": (repo / rel).stat().st_size}
            for rel in MODIFIED_BLOBS
        }
        manifest_dst.parent.mkdir(parents=True, exist_ok=True)
        manifest_dst.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        created.append(manifest_rel)
    except Exception:
        for rel in reversed(created):
            try: (repo / rel).unlink()
            except OSError: pass
        for rel in replaced:
            (repo / rel).write_bytes(originals[rel])
        raise

    print("J3 overlay applied to the verified baseline.")
    print("No commit, push, pull request, or merge was performed.")
    print("Run: python3 Nebula-Kernel/Source/EUK/scripts/audit_j3.py")
    print("Run: python3 Nebula-Kernel/Source/EUK/scripts/test_j3.py")
    print("Run: python3 Nebula-Kernel/Source/EUK/scripts/test_j3_integration.py")

if __name__ == "__main__":
    main()
