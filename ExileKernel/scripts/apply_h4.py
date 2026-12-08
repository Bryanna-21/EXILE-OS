#!/usr/bin/env python3
"""Safely apply a H4 overlay ZIP to the intended checkout; never touches Kernel/ or main."""
import argparse
import pathlib
import subprocess
import zipfile

BASELINE = "750acc55ace35618798dd47625f59518f8747bc0"
BRANCH = "delivery/euk-h4-teardown-integration-2026-12-08"
ALLOWED_PREFIXES = ("ExileKernel/src/h4/", "ExileKernel/scripts/",
                    "ExileKernel/docs/H4_", ".github/workflows/euk-h4.yml",
                    "ExileKernel/src/h2/", "ExileKernel/src/e3/vm/",
                    "ExileKernel/src/kernel.rs", "ExileKernel/scripts/build.py",
                    "H4_MANIFEST.json")

def safe_member_path(name: str) -> pathlib.PurePosixPath:
    path = pathlib.PurePosixPath(name)
    if path.is_absolute() or ".." in path.parts or not path.parts:
        raise ValueError(f"unsafe archive path: {name}")
    if name.startswith("Kernel/") or name == "Cargo.toml" or name.startswith(".git/"):
        raise ValueError(f"protected path is forbidden: {name}")
    if not any(name == prefix or name.startswith(prefix) for prefix in ALLOWED_PREFIXES):
        raise ValueError(f"path is outside H4 allowlist: {name}")
    return path

def verify_checkout(root: pathlib.Path) -> None:
    branch = subprocess.check_output(["git", "branch", "--show-current"], cwd=root, text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain"], cwd=root, text=True).strip()
    if dirty:
        raise SystemExit("refusing to overwrite a checkout with local changes")
    if branch != BRANCH:
        raise SystemExit(f"refusing to apply on {branch!r}; expected {BRANCH!r}")
    subprocess.run(["git", "merge-base", "--is-ancestor", BASELINE, "HEAD"], cwd=root, check=True)

def apply_archive(root: pathlib.Path, archive: pathlib.Path) -> None:
    verify_checkout(root)
    with zipfile.ZipFile(archive) as bundle:
        if bundle.testzip() is not None:
            raise SystemExit("ZIP CRC validation failed")
        members = [(item, safe_member_path(item.filename)) for item in bundle.infolist()
                   if not item.is_dir()]
        for item, path in members:
            destination = root.joinpath(*path.parts)
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(bundle.read(item))
    print(f"Applied {len(members)} allowlisted H4 overlay files")

def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--repo", type=pathlib.Path, default=pathlib.Path.cwd())
    parser.add_argument("--archive", type=pathlib.Path)
    args = parser.parse_args()
    if args.archive:
        apply_archive(args.repo.resolve(), args.archive.resolve())
    else:
        verify_checkout(args.repo.resolve())
        print("H4 checkout branch and baseline verified")

if __name__ == "__main__":
    main()
