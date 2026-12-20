#!/usr/bin/env python3
"""Apply the U4 payload to an EXILE-OS checkout, transactionally and idempotently.

Layout expected next to this script (the delivery zip):  u4_manifest.json, payload/<repo paths>.
Run from anywhere:  python3 apply_u4.py --repo <checkout root> [--check]

Rules:
  * the checkout must contain Nebula-Kernel/Source/EUK/src/kernel.rs; every `modified` file must match the
    baseline hash in the manifest (or already match the delivered hash); anything else is an
    unexpected version and the whole run is rejected before a byte is written;
  * every `new` file must be absent or already identical; a different existing file is a user
    change and is never overwritten;
  * originals of modified files are copied to <repo>/.u4-apply-backup/<stamp>/ (never reusing or
    overwriting an existing backup directory);
  * all writes are staged, then moved into place; on any failure everything already written is
    rolled back and the exit status is non-zero;
  * a second run on an already-applied tree changes nothing and exits 0.
Exit codes: 0 applied or already applied (or --check ok), 1 refused or failed.
"""
import argparse, hashlib, json, os, pathlib, shutil, sys, tempfile, time

HERE = pathlib.Path(__file__).resolve().parent


def sha(b):
    return hashlib.sha256(b).hexdigest()


def fail(msg):
    print("apply_u4: " + msg, file=sys.stderr)
    sys.exit(1)


def locate_manifest():
    for c in (HERE / "u4_manifest.json", HERE.parent / "u4_manifest.json"):
        if c.is_file():
            return c
    fail("u4_manifest.json not found next to this script")


def payload_file(base, rel):
    for c in (base / "payload" / rel, base / rel):
        if c.is_file():
            return c
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--repo", default=".")
    ap.add_argument("--check", action="store_true", help="verify and report only; write nothing")
    a = ap.parse_args()
    repo = pathlib.Path(a.repo).resolve()
    if not (repo / "Nebula-Kernel/Source/EUK/src/kernel.rs").is_file():
        fail(f"{repo} is not an EXILE-OS checkout (Nebula-Kernel/Source/EUK/src/kernel.rs missing)")
    mpath = locate_manifest()
    manifest = json.loads(mpath.read_text(encoding="utf-8"))
    if manifest.get("schema") != 1:
        fail("unsupported manifest schema")
    base = mpath.parent
    if not (base / "payload").is_dir():
        fail("this in-repository helper is not the delivery applier; use the packaged U4-APPLY.ps1")

    plan, already, problems = [], 0, []
    for e in manifest["files"]:
        rel = e["path"]
        if rel.startswith("/") or ".." in pathlib.PurePosixPath(rel).parts:
            fail(f"unsafe path in manifest: {rel}")
        src = payload_file(base, rel)
        if src is None:
            problems.append(f"payload file missing: {rel}")
            continue
        data = src.read_bytes()
        if sha(data) != e["sha256"]:
            problems.append(f"payload corrupted (hash mismatch): {rel}")
            continue
        dst = repo / rel
        cur = dst.read_bytes() if dst.is_file() else None
        if e["kind"] == "new":
            if cur is None:
                plan.append((rel, data, None, e))
            elif sha(cur) == e["sha256"]:
                already += 1
            else:
                problems.append(f"{rel} already exists with different content (user change?); refusing to overwrite")
        else:
            if cur is None:
                problems.append(f"{rel} is missing; unexpected baseline")
            elif sha(cur) == e["sha256"]:
                already += 1
            elif sha(cur) == e["base_sha256"]:
                plan.append((rel, data, cur, e))
            else:
                problems.append(f"{rel} is neither the baseline nor the U4 version (sha256 {sha(cur)[:12]}); "
                                f"apply the U2/U3 deliveries first or resolve local edits")
    if problems:
        for p in problems:
            print("apply_u4: REFUSED: " + p, file=sys.stderr)
        fail(f"{len(problems)} problem(s); nothing was changed")
    if not plan:
        mcopy = repo / "Nebula-Kernel/Source/EUK/u4_manifest.json"
        if not mcopy.exists() and not a.check:
            mcopy.write_bytes(mpath.read_bytes())
        print(f"U4 already applied ({already} files identical); nothing to do")
        return
    if a.check:
        print(f"U4 can be applied cleanly: {len(plan)} file(s) to write, {already} already in place")
        return

    stamp = time.strftime("%Y%m%d-%H%M%S")
    backup = repo / ".u4-apply-backup" / stamp
    n = 0
    while backup.exists():
        n += 1
        backup = repo / ".u4-apply-backup" / f"{stamp}-{n}"
    done = []  # (dst, original bytes or None, original mode)
    stage = pathlib.Path(tempfile.mkdtemp(prefix="u4-stage-", dir=repo))
    try:
        for rel, data, cur, e in plan:  # stage everything first
            t = stage / rel
            t.parent.mkdir(parents=True, exist_ok=True)
            t.write_bytes(data)
            os.chmod(t, 0o755 if e.get("executable") else 0o644)
        for rel, data, cur, e in plan:
            dst = repo / rel
            if cur is not None:
                b = backup / rel
                b.parent.mkdir(parents=True, exist_ok=True)
                b.write_bytes(cur)
            dst.parent.mkdir(parents=True, exist_ok=True)
            mode = dst.stat().st_mode if dst.exists() else None
            os.replace(stage / rel, dst)
            done.append((dst, cur, mode))
        for rel, data, cur, e in plan:  # verify what landed
            if sha((repo / rel).read_bytes()) != e["sha256"]:
                raise OSError(f"post-write verification failed: {rel}")
    except Exception as exc:
        for dst, cur, mode in reversed(done):
            try:
                if cur is None:
                    dst.unlink(missing_ok=True)
                else:
                    dst.write_bytes(cur)
                    if mode is not None:
                        os.chmod(dst, mode)
            except OSError as e2:
                print(f"apply_u4: ROLLBACK ERROR on {dst}: {e2}", file=sys.stderr)
        shutil.rmtree(stage, ignore_errors=True)
        fail(f"failed ({exc}); rolled back {len(done)} file(s)")
    shutil.rmtree(stage, ignore_errors=True)
    # Keep a copy of the manifest in the tree so audit_u4.py / make_u4_manifest.py can verify it later.
    mcopy = repo / "Nebula-Kernel/Source/EUK/u4_manifest.json"
    if not mcopy.exists():
        mcopy.write_bytes(mpath.read_bytes())
    print(f"U4 applied: {len(plan)} file(s) written, {already} already in place"
          + (f"; originals saved in {backup}" if backup.exists() else ""))


if __name__ == "__main__":
    main()
