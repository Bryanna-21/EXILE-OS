#!/usr/bin/env python3
"""Generate Nebula-Kernel/Source/EUK/u4_manifest.json and the SHA-256 sums for the U4 payload.

For every delivered file the manifest records its repo-relative path, whether it is `new` or
`modified` relative to the verified baseline commit, the SHA-256 of the delivered content, and for
modified files the SHA-256 of the baseline content (`base_sha256`) that apply_u4.py requires.
Usage: make_u4_manifest.py [--write] [--sums PATH]   (default: print a check summary only)
"""
import hashlib, json, os, pathlib, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
BASE = os.environ.get("EUK_U4_BASE", "09bc964c134ad9615a3ea88cafdeec8bf4b5aad9")

NEW = [f"Nebula-Kernel/Source/EUK/src/u4/{n}.rs" for n in (
    "mod", "error", "pf_error", "region", "cause", "diagnosis", "report", "trap_memory",
    "live_check", "handler_check", "bringup", "runtime", "probes", "tests")] + [
    f"Nebula-Kernel/Source/EUK/scripts/{n}" for n in ("test_u4.py", "audit_u4.py", "u4_qemu_test.py", "apply_u4.py", "test_apply_u4.py", "make_u4_manifest.py")] + [
    "Nebula-Kernel/Source/EUK/docs/U4_IMPLEMENTATION_PLAN.md", "Nebula-Kernel/Source/EUK/docs/U4_IMPLEMENTATION_REPORT.md",
    "Nebula-Kernel/Source/EUK/docs/U4_HIGH_HALF_TRAPS.md", ".github/workflows/euk-u4.yml"]
MODIFIED = ["Nebula-Kernel/Source/EUK/src/kernel.rs", "Nebula-Kernel/Source/EUK/scripts/build.py", "Nebula-Kernel/Source/EUK/src/stacks.rs",
            "Nebula-Kernel/Source/EUK/src/traps.rs", "Nebula-Kernel/Source/EUK/src/h3/tests.rs"]
MANIFEST = "Nebula-Kernel/Source/EUK/u4_manifest.json"


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def base_blob(rel):
    r = subprocess.run(["git", "show", f"{BASE}:{rel}"], cwd=REPO, capture_output=True)
    return r.stdout if r.returncode == 0 else None


def build():
    entries = []
    for rel in NEW + MODIFIED:
        p = REPO / rel
        if not p.is_file():
            raise SystemExit(f"missing deliverable: {rel}")
        e = {"path": rel, "kind": "new" if rel in NEW else "modified", "sha256": sha(p.read_bytes()),
             "bytes": p.stat().st_size, "executable": rel.endswith(".py")}
        old = base_blob(rel)
        if e["kind"] == "modified":
            if old is None:
                raise SystemExit(f"modified file absent from baseline {BASE}: {rel}")
            e["base_sha256"] = sha(old)
        elif old is not None:
            raise SystemExit(f"'new' file already exists in baseline {BASE}: {rel}")
        entries.append(e)
    return {"mission": "EUK U4 high-half trap and fault readiness", "baseline_commit": BASE,
            "schema": 1, "files": entries}


def main():
    m = build()
    if "--write" in sys.argv:
        (REPO / MANIFEST).write_text(json.dumps(m, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {MANIFEST} ({len(m['files'])} files)")
    if "--sums" in sys.argv:
        out = pathlib.Path(sys.argv[sys.argv.index("--sums") + 1])
        lines = [f"{e['sha256']}  {e['path']}" for e in m["files"]]
        lines.append(f"{sha((REPO / MANIFEST).read_bytes())}  {MANIFEST}")
        out.write_text("\n".join(lines) + "\n", encoding="utf-8")
        print(f"wrote {out}")
    mf = REPO / MANIFEST
    if "--write" not in sys.argv and mf.is_file():
        on_disk = json.loads(mf.read_text(encoding="utf-8"))
        if on_disk != m:
            sys.exit("u4_manifest.json does not match the working tree; regenerate with --write")
        print("u4_manifest.json matches the tree")
    print(f"{sum(e['kind'] == 'new' for e in m['files'])} new + {sum(e['kind'] == 'modified' for e in m['files'])} modified files")


if __name__ == "__main__":
    main()
