#!/usr/bin/env python3
"""Build an independently extractable H4 overlay ZIP and verify its checksums."""
import argparse
import hashlib
import pathlib
import subprocess
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parent
BASELINE = "750acc55ace35618798dd47625f59518f8747bc0"
BRANCH = "delivery/euk-h4-teardown-integration-2026-12-08"

def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], cwd=REPO, text=True).strip()

def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", type=pathlib.Path,
                        default=REPO / "EUK-H4-TEARDOWN-INTEGRATION-COMPLETE.zip")
    args = parser.parse_args()
    branch = git("branch", "--show-current")
    if branch != BRANCH:
        raise SystemExit(f"wrong branch: {branch}")
    head = git("rev-parse", "HEAD")
    subprocess.run(["git", "merge-base", "--is-ancestor", BASELINE, head], cwd=REPO, check=True)
    names = git("diff", "--name-only", f"{BASELINE}..{head}").splitlines()
    names = sorted(n for n in names if n and not n.startswith("Kernel/")
                   and n != "Cargo.toml" and not n.startswith(".git/"))
    if not names:
        raise SystemExit("no H4 changes to package")
    hashes = {}
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(args.output, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as bundle:
        for name in names:
            path = REPO / name
            if not path.is_file():
                raise SystemExit(f"missing changed file: {name}")
            data = path.read_bytes()
            hashes[name] = hashlib.sha256(data).hexdigest()
            bundle.writestr(name, data)
        sums = "".join(f"{digest}  {name}\n" for name, digest in hashes.items())
        bundle.writestr("H4_SHA256SUMS.txt", sums.encode())
        metadata = (f"branch={branch}\nbaseline={BASELINE}\nfinal_commit={head}\n"
                    f"tracked_overlay_files={len(names)}\n")
        bundle.writestr("H4_DELIVERY.txt", metadata.encode())
    with zipfile.ZipFile(args.output) as bundle:
        if bundle.testzip() is not None:
            raise SystemExit("ZIP integrity check failed")
        with tempfile.TemporaryDirectory(prefix="h4-verify-") as temp:
            bundle.extractall(temp)
            extracted = pathlib.Path(temp)
            for name, digest in hashes.items():
                actual = hashlib.sha256((extracted / name).read_bytes()).hexdigest()
                if actual != digest:
                    raise SystemExit(f"checksum mismatch: {name}")
            if len([p for p in extracted.rglob("*") if p.is_file()]) != len(names) + 2:
                raise SystemExit("fresh extraction inventory mismatch")
    digest = hashlib.sha256(args.output.read_bytes()).hexdigest()
    args.output.with_suffix(args.output.suffix + ".sha256").write_text(
        f"{digest}  {args.output.name}\n", encoding="utf-8")
    print(f"ZIP VERIFIED: {args.output} ({args.output.stat().st_size} bytes)")
    print(f"SHA256 {digest}")
    print(f"BASELINE {BASELINE}")
    print(f"FINAL {head}")
    print(f"FILES {len(names)}")

if __name__ == "__main__":
    main()
