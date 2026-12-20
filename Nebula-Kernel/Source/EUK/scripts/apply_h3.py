#!/usr/bin/env python3
"""Safely integrate the dormant H3 module and wire its validation into repository CI.

Run from the repository root:
    python3 Nebula-Kernel/Source/EUK/scripts/apply_h3.py

The patcher changes only kernel.rs, the two Mission-F host harness module lists,
and the existing EUK validation workflow. It never activates H3 from the boot path.
"""
from pathlib import Path
import argparse
import hashlib
import os
import tempfile

parser = argparse.ArgumentParser()
parser.add_argument(
    "--root", type=Path, default=Path(__file__).resolve().parents[1],
    help="ExileKernel directory (defaults to this script's parent project)",
)
parser.add_argument("--skip-base-check", action="store_true", help=argparse.SUPPRESS)
args = parser.parse_args()
exile = args.root.resolve()
repo = exile.parent

# Git blob IDs from the verified main commit. Normalize CRLF so Windows checkouts
# with core.autocrlf enabled still verify against the exact repository blobs.
EXPECTED_BLOBS = {
    "kernel": "f648c3f790fa553694eb228bd15cb12a8a161bc5",
    "test_f4": "eab56b390ffb3893a3f6ae978e4a426dd5f1e44b",
    "test_all": "e5bfc38f71a92388b5f49a4de51cb8a72bc2ccde",
    "workflow": "b2a9c72092fbcede9a26ec5965e4750e44425870",
}

def git_blob_sha(path: Path) -> str:
    data = path.read_bytes().replace(b"\r\n", b"\n")
    header = f"blob {len(data)}\0".encode("ascii")
    return hashlib.sha1(header + data).hexdigest()

def patch_text(path: Path, replacements: tuple[tuple[str, str], ...]) -> tuple[str, bool]:
    if not path.is_file():
        raise SystemExit(f"Required integration file is missing: {path}")
    original = path.read_text(encoding="utf-8")
    updated = original
    changed = False
    for old, new in replacements:
        if new in updated:
            if updated.count(new) != 1:
                raise SystemExit(f"Integration marker is duplicated in {path}")
            continue
        count = updated.count(old)
        if count != 1:
            raise SystemExit(
                f"Expected exactly one integration anchor in {path}; found {count}. "
                "No files were written."
            )
        updated = updated.replace(old, new, 1)
        changed = True
    return updated, changed

kernel = exile / "src" / "kernel.rs"
test_f4 = exile / "scripts" / "test_f4.py"
test_all = exile / "scripts" / "test.py"
workflow = repo / ".github" / "workflows" / "euk-u2.yml"

changes = {
    kernel: ((
        "#[allow(dead_code)]\nmod h2;\n#[cfg(euk_high_half)]",
        "#[allow(dead_code)]\nmod h2;\n// H3 reclamation manager is compiled but never invoked by the boot path.\n#[allow(dead_code)]\nmod h3;\n#[cfg(euk_high_half)]",
    ),),
    test_f4: ((
        '    ("frame_alloc", ROOT / "src" / "frame_alloc.rs"),\n'
        '    ("virt_addr", ROOT / "src" / "virt_addr.rs"),',
        '    ("frame_alloc", ROOT / "src" / "frame_alloc.rs"),\n'
        '    ("h2", ROOT / "src" / "h2" / "mod.rs"),\n'
        '    ("virt_addr", ROOT / "src" / "virt_addr.rs"),',
    ),),
    test_all: ((
        '    ("frame_alloc", root / "src" / "frame_alloc.rs"),\n'
        '    ("virt_addr", root / "src" / "virt_addr.rs"),',
        '    ("frame_alloc", root / "src" / "frame_alloc.rs"),\n'
        '    ("h2", root / "src" / "h2" / "mod.rs"),\n'
        '    ("virt_addr", root / "src" / "virt_addr.rs"),',
    ),),
    workflow: (
        (
            "name: EUK F4 and U2 Candidate Validation",
            "name: EUK F4, U2 and H3 Candidate Validation",
        ),
        (
            "      - delivery/euk-f4-clean-2026-12-06\n    paths:",
            "      - delivery/euk-f4-clean-2026-12-06\n"
            "      - delivery/euk-h3-memory-reclamation-2026-12-07\n"
            "      - main\n    paths:",
        ),
        (
            "      - name: Run U2 host tests\n",
            "      - name: Audit and test H3\n"
            "        run: |\n"
            "          python3 Nebula-Kernel/Source/EUK/scripts/audit_h3.py\n"
            "          python3 Nebula-Kernel/Source/EUK/scripts/test_apply_h3.py\n"
            "          python3 Nebula-Kernel/Source/EUK/scripts/test_h3.py\n\n"
            "      - name: Run U2 host tests\n",
        ),
    ),
}

prepared = {}
labels = {kernel: "kernel", test_f4: "test_f4", test_all: "test_all", workflow: "workflow"}
for path, replacements in changes.items():
    content, changed = patch_text(path, replacements)
    if changed and not args.skip_base_check:
        actual = git_blob_sha(path)
        expected = EXPECTED_BLOBS[labels[path]]
        if actual != expected:
            raise SystemExit(
                f"Base verification failed for {path}: expected Git blob {expected}, "
                f"found {actual}. No files were written. Check out the verified main commit."
            )
    prepared[path] = (content, changed)

pending = {path: content for path, (content, changed) in prepared.items() if changed}
if not pending:
    print("H3 integration already applied; no changes.")
else:
    # Write all replacements atomically as a set. If any write fails, restore
    # every original file from memory before reporting the error.
    originals = {path: path.read_bytes() for path in pending}
    written = []
    try:
        for index, (path, content) in enumerate(pending.items()):
            with tempfile.NamedTemporaryFile(
                mode="w", encoding="utf-8", newline="", prefix=".h3-patch-",
                dir=path.parent, delete=False,
            ) as temp_file:
                temp_file.write(content)
                temp = Path(temp_file.name)
            os.replace(temp, path)
            written.append(path)
    except Exception:
        for path in written:
            path.write_bytes(originals[path])
        raise
    print("H3 integration applied:")
    for path in pending:
        print(f"  {path.relative_to(repo)}")
    print("H3 remains dormant; default boot behavior is unchanged.")
