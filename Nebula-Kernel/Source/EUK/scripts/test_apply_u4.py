#!/usr/bin/env python3
"""Tests for apply_u4.py against synthetic checkouts: clean apply, idempotence, already-applied
detection, unexpected baseline, user-modified new file, corrupted payload, rollback after a
mid-way failure, --check, backup preservation, and path-traversal rejection."""
import hashlib, json, os, pathlib, shutil, subprocess, sys, tempfile

SCRIPT = pathlib.Path(__file__).resolve().parent / "apply_u4.py"
fails = []


def sha(b):
    return hashlib.sha256(b).hexdigest()


def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + detail) if (detail and not ok) else ""))
    if not ok:
        fails.append(name)


def snapshot(repo):
    return {str(p.relative_to(repo)): p.read_bytes() for p in sorted(repo.rglob("*")) if p.is_file() and ".u4-apply-backup" not in p.parts}


def make(tmp, files=None):
    """Returns (repo, delivery). Baseline kernel.rs/build.py; delivery adds u4 files."""
    repo, deliv = tmp / "repo", tmp / "deliv"
    (repo / "Nebula-Kernel/Source/EUK/src").mkdir(parents=True)
    (repo / "Nebula-Kernel/Source/EUK/src/kernel.rs").write_bytes(b"base kernel\n")
    (repo / "Nebula-Kernel/Source/EUK/src/traps.rs").write_bytes(b"base traps\n")
    spec = files or [
        ("Nebula-Kernel/Source/EUK/src/kernel.rs", "modified", b"new kernel\n", b"base kernel\n"),
        ("Nebula-Kernel/Source/EUK/src/traps.rs", "modified", b"new traps\n", b"base traps\n"),
        ("Nebula-Kernel/Source/EUK/src/u4/mod.rs", "new", b"pub mod a;\n", None),
        ("Nebula-Kernel/Source/EUK/scripts/x_u4.py", "new", b"#!/usr/bin/env python3\n", None),
    ]
    entries = []
    for rel, kind, new, old in spec:
        (deliv / "payload" / rel).parent.mkdir(parents=True, exist_ok=True)
        (deliv / "payload" / rel).write_bytes(new)
        e = {"path": rel, "kind": kind, "sha256": sha(new), "bytes": len(new), "executable": rel.endswith(".py")}
        if old is not None:
            e["base_sha256"] = sha(old)
        entries.append(e)
    (deliv / "u4_manifest.json").write_text(json.dumps({"schema": 1, "baseline_commit": "x", "files": entries}))
    shutil.copy(SCRIPT, deliv / "apply_u4.py")
    return repo, deliv


def run(deliv, repo, *extra):
    r = subprocess.run([sys.executable, str(deliv / "apply_u4.py"), "--repo", str(repo), *extra], capture_output=True, text=True)
    return r.returncode, r.stdout + r.stderr


with tempfile.TemporaryDirectory(prefix="u4-apply-") as t:
    t = pathlib.Path(t)

    # clean apply
    repo, deliv = make(t / "a")
    before = snapshot(repo)
    code, out = run(deliv, repo, "--check")
    check("--check succeeds and writes nothing", code == 0 and snapshot(repo) == before and "can be applied" in out, out)
    code, out = run(deliv, repo)
    check("clean apply exits 0", code == 0 and "U4 applied: 4" in out, out)
    check("modified files updated, new files created", (repo / "Nebula-Kernel/Source/EUK/src/kernel.rs").read_bytes() == b"new kernel\n"
          and (repo / "Nebula-Kernel/Source/EUK/src/u4/mod.rs").exists())
    bk = list((repo / ".u4-apply-backup").glob("*/Nebula-Kernel/Source/EUK/src/kernel.rs"))
    check("originals of modified files are backed up", len(bk) == 1 and bk[0].read_bytes() == b"base kernel\n")
    check("executable bit follows the manifest", os.access(repo / "Nebula-Kernel/Source/EUK/scripts/x_u4.py", os.X_OK))
    after = snapshot(repo)
    code, out = run(deliv, repo)
    check("second run is idempotent (exit 0, nothing changes)", code == 0 and "already applied" in out and snapshot(repo) == after, out)
    code, out = run(deliv, repo, "--check")
    check("--check on an applied tree reports nothing to do", code == 0 and "already applied" in out)

    # unexpected baseline
    repo, deliv = make(t / "b")
    (repo / "Nebula-Kernel/Source/EUK/src/kernel.rs").write_bytes(b"someone else's kernel\n")
    before = snapshot(repo)
    code, out = run(deliv, repo)
    check("unexpected baseline version is rejected, nothing written", code == 1 and "neither the baseline" in out and snapshot(repo) == before, out)
    check("no backup directory is created on refusal", not (repo / ".u4-apply-backup").exists())

    # user-modified new file
    repo, deliv = make(t / "c")
    (repo / "Nebula-Kernel/Source/EUK/src/u4").mkdir(parents=True)
    (repo / "Nebula-Kernel/Source/EUK/src/u4/mod.rs").write_bytes(b"user work\n")
    before = snapshot(repo)
    code, out = run(deliv, repo)
    check("existing different new file is never overwritten", code == 1 and "refusing to overwrite" in out and snapshot(repo) == before, out)

    # corrupted payload
    repo, deliv = make(t / "d")
    (deliv / "payload/Nebula-Kernel/Source/EUK/src/traps.rs").write_bytes(b"tampered\n")
    before = snapshot(repo)
    code, out = run(deliv, repo)
    check("corrupted payload is rejected before writing", code == 1 and "hash mismatch" in out and snapshot(repo) == before, out)

    # missing payload file
    repo, deliv = make(t / "e")
    (deliv / "payload/Nebula-Kernel/Source/EUK/src/u4/mod.rs").unlink()
    code, out = run(deliv, repo)
    check("missing payload file is rejected", code == 1 and "payload file missing" in out)

    # not a checkout
    code, out = run(deliv, t / "nonexistent")
    check("non-checkout directory is rejected", code == 1 and "not an EXILE-OS checkout" in out, out)

    # rollback: a new file whose parent path is a regular file fails after the two modified files were written
    repo, deliv = make(t / "f", [
        ("Nebula-Kernel/Source/EUK/src/kernel.rs", "modified", b"new kernel\n", b"base kernel\n"),
        ("Nebula-Kernel/Source/EUK/src/traps.rs", "modified", b"new traps\n", b"base traps\n"),
        ("Nebula-Kernel/Source/EUK/src/blocker/mod.rs", "new", b"x\n", None),
    ])
    (repo / "Nebula-Kernel/Source/EUK/src/blocker").write_bytes(b"a regular file in the way\n")
    before = snapshot(repo)
    code, out = run(deliv, repo)
    check("mid-way failure exits non-zero and rolls back every written file",
          code == 1 and "rolled back" in out and snapshot(repo) == before, out)
    check("no staging directory is left behind", not list(repo.glob("u4-stage-*")))

    # backups are never reused: pre-create one with the same stamp prefix; apply must still succeed and keep it
    repo, deliv = make(t / "g")
    (repo / ".u4-apply-backup/keep").mkdir(parents=True)
    (repo / ".u4-apply-backup/keep/note").write_text("user")
    code, out = run(deliv, repo)
    check("pre-existing backup content is preserved", code == 0 and (repo / ".u4-apply-backup/keep/note").read_text() == "user")

    # path traversal in manifest
    repo, deliv = make(t / "h")
    m = json.loads((deliv / "u4_manifest.json").read_text())
    m["files"][2]["path"] = "Nebula-Kernel/Source/EUK/../../evil.rs"
    (deliv / "u4_manifest.json").write_text(json.dumps(m))
    code, out = run(deliv, repo)
    check("path traversal in the manifest is rejected", code == 1 and "unsafe path" in out and not (t / "h/evil.rs").exists() and not (t / "evil.rs").exists(), out)

if fails:
    print("APPLY U4 TESTS FAIL:", ", ".join(fails))
    sys.exit(1)
print("apply_u4 tests: all PASS")
