#!/usr/bin/env python3
"""Apply the I1 integration to a clean checkout.

Run from the repository root after copying the I1 overlay files into place:
    python3 Nebula-Kernel/Source/EUK/scripts/apply_i1.py [--check]

Only two existing files change: `src/kernel.rs` (one cfg-gated, dormant `mod i1;`) and
`scripts/build.py` (the `--i1` flag and its cfg wiring). Both are verified against the base
commit's git blob ids first; nothing is written unless every anchor matches exactly once.
"""
from pathlib import Path
import argparse
import hashlib

parser = argparse.ArgumentParser()
parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1],
                    help="ExileKernel directory (defaults to this script's project)")
parser.add_argument("--check", action="store_true", help="verify only; write nothing")
parser.add_argument("--skip-base-check", action="store_true", help=argparse.SUPPRESS)
args = parser.parse_args()
exile = args.root.resolve()

# Git blob ids at base main commit 0eed7708552eb8480307786c9cf6715e2ab8177f.
BASE_BLOBS = {
    "src/kernel.rs": "182179c0ec5a7439221b1d90c5abd735eb95202c",
    "scripts/build.py": "87942e55aac3335347a6fe273c34a80c79b6a5c3",
}

KERNEL_OLD = "#[cfg(euk_g3)]\n#[allow(dead_code)]\nmod g3;\n"
KERNEL_NEW = KERNEL_OLD + (
    "// I1 device resource management: dormant, compiled only by --i1; the boot path never calls it.\n"
    "#[cfg(euk_i1)]\n#[allow(dead_code)]\nmod i1;\n"
)
BUILD_REPLACEMENTS = (
    ("p.add_argument('--g4',",
     "p.add_argument('--i1', action='store_true', help='I1: compile the dormant device resource management layer; "
     "builds on G3 (so G1/G2 compile and discovery behave as in --g3), activates no hardware')\np.add_argument('--g4',"),
    ("a = p.parse_args()\n",
     "a = p.parse_args()\nif a.i1: a.g3 = True  # I1 builds on G3 metadata (and thus G1/G2); it activates no hardware\n"),
    ("(['--cfg','euk_g3'] if a.g3 else [])",
     "(['--cfg','euk_g3'] if a.g3 else []) + (['--cfg','euk_i1'] if a.i1 else [])"),
)


def blob(data: bytes) -> str:
    data = data.replace(b"\r\n", b"\n")
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def patch(path: Path, replacements, rel: str):
    if not path.is_file():
        raise SystemExit(f"Required file is missing: {path}")
    original = path.read_text(encoding="utf-8")
    updated, changed = original, False
    for old, new in replacements:
        if new in updated:
            if updated.count(new) != 1:
                raise SystemExit(f"Integration marker duplicated in {path}")
            continue
        if not changed and not args.skip_base_check and blob(path.read_bytes()) != BASE_BLOBS[rel]:
            raise SystemExit(f"{rel} is neither the verified base nor already patched; refusing. No files written.")
        n = updated.count(old)
        if n != 1:
            raise SystemExit(f"Expected exactly one anchor in {rel}; found {n}. No files were written.")
        updated = updated.replace(old, new, 1)
        changed = True
    return updated, changed


plan = {
    exile / "src" / "kernel.rs": ((KERNEL_OLD, KERNEL_NEW),),
    exile / "scripts" / "build.py": BUILD_REPLACEMENTS,
}
results = [(p, *patch(p, r, str(p.relative_to(exile)).replace("\\", "/"))) for p, r in plan.items()]

required = [exile / "src" / "i1" / "mod.rs", exile / "scripts" / "audit_i1.py", exile / "scripts" / "test_i1.py"]
missing = [str(p) for p in required if not p.is_file()]
if missing:
    raise SystemExit("I1 overlay files are missing (copy the overlay first):\n" + "\n".join(missing))

if args.check:
    pending = [str(p) for p, _, changed in results if changed]
    if pending:
        raise SystemExit("I1 integration NOT applied: " + ", ".join(pending))
    raise SystemExit(print("I1 integration is applied.") or 0)
for path, text, changed in results:
    if changed:
        path.write_text(text, encoding="utf-8", newline="\n")
        print(f"patched {path}")
    else:
        print(f"already applied: {path}")
print("I1 integration complete. I1 remains dormant; the default boot path is unchanged.")
