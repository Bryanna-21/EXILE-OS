#!/usr/bin/env python3
"""Guarded G5 installer. It never stages, commits, pushes, or merges."""
from pathlib import Path
import os
import shutil
import stat
import subprocess
import sys
import tempfile

BASE = "d8a0a587dadc6faec9ebc65480ab160c858e7442"
BRANCH = "euk/mission-g5-user-process-isolation"
ROOT = Path(__file__).resolve().parent
KERNEL = ROOT / "ExileKernel/src/kernel.rs"
BUILD = ROOT / "ExileKernel/scripts/build.py"
TEST = ROOT / "ExileKernel/scripts/test.py"
G5_DIR = ROOT / "ExileKernel/src/g5"

EXPECTED = {
    "mod.rs", "abi.rs", "access_control.rs", "arguments.rs", "audit.rs",
    "capability_owner.rs", "capability_transfer.rs", "copy_user.rs", "dispatch.rs",
    "entry.rs", "errors.rs", "handle_access.rs", "handlers.rs", "integration.rs",
    "ipc_policy.rs", "numbers.rs", "policy.rs", "process_identity.rs",
    "process_policy_table.rs", "owner_context.rs", "return_path.rs",
    "return_validation.rs", "security_context.rs", "selftest.rs", "service.rs",
    "syscall_frame.rs", "syscall_registry.rs", "user_range.rs", "user_string.rs",
}

def run(*args: str) -> str:
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()

def fail(message: str) -> None:
    raise SystemExit(f"G5 installer refused: {message}")

if not (ROOT / ".git").exists():
    fail("run this script from an extracted package inside the EXILE-OS git checkout")
try:
    head = run("git", "rev-parse", "HEAD")
    branch = run("git", "branch", "--show-current")
except (FileNotFoundError, subprocess.CalledProcessError) as exc:
    fail(f"git inspection failed: {exc}")
if head != BASE:
    fail(f"expected exact base {BASE}, found {head}; do not apply to a different revision")
created_branch = False
if branch not in ("main", BRANCH):
    fail(f"expected branch 'main' at base or '{BRANCH}', found '{branch}'")

# Never overwrite tracked work, even if the G5 package files are untracked.
try:
    subprocess.run(["git", "diff", "--quiet", "HEAD", "--"], cwd=ROOT, check=True)
    subprocess.run(["git", "diff", "--cached", "--quiet"], cwd=ROOT, check=True)
except subprocess.CalledProcessError:
    fail("tracked worktree or index is not clean; preserve and resolve existing changes first")

if branch == "main":
    exists = subprocess.run(
        ["git", "show-ref", "--verify", "--quiet", f"refs/heads/{BRANCH}"],
        cwd=ROOT,
    ).returncode == 0
    if exists:
        fail(f"target branch {BRANCH} already exists; refusing to overwrite it")

if not G5_DIR.is_dir():
    fail("missing ExileKernel/src/g5 source directory; extract the complete archive first")
actual = {p.name for p in G5_DIR.glob("*.rs")}
if actual != EXPECTED:
    fail(f"G5 source inventory mismatch (missing={sorted(EXPECTED-actual)}, extra={sorted(actual-EXPECTED)})")
for name in EXPECTED:
    path = G5_DIR / name
    if not path.is_file() or path.stat().st_size < 120:
        fail(f"missing or unexpectedly small source file: {path.relative_to(ROOT)}")

for path in (KERNEL, BUILD, TEST):
    if not path.is_file():
        fail(f"required integration file missing: {path.relative_to(ROOT)}")
originals = {p: p.read_text(encoding="utf-8") for p in (KERNEL, BUILD, TEST)}
new = dict(originals)

kernel_anchor = "#[cfg(euk_g4)]\n#[allow(dead_code)]\nmod g4;"
if "mod g5;" in new[KERNEL]:
    fail("kernel.rs already contains a G5 module declaration")
if kernel_anchor not in new[KERNEL]:
    fail("kernel.rs G4 module integration anchor does not match the audited base")
new[KERNEL] = new[KERNEL].replace(kernel_anchor, kernel_anchor + "\n// G5 syscall policy and security adapters; compiled only by --g5.\n#[cfg(euk_g5)]\n#[allow(dead_code)]\nmod g5;", 1)

if "--g5" in new[BUILD]:
    fail("build.py already contains a --g5 option")
parse_anchor = "a = p.parse_args()"
if new[BUILD].count(parse_anchor) != 1:
    fail("build.py argument parser anchor does not match the audited base")
new[BUILD] = new[BUILD].replace(parse_anchor, "p.add_argument('--g5', action='store_true', help='G5: compile the opt-in user-mode syscall policy and security adapters')\n" + parse_anchor + "\nif a.g5:\n    a.d6 = True\n    a.g4 = True", 1)
d6_cfg = "(['--cfg','euk_d6'] if a.d6 else [])"
if new[BUILD].count(d6_cfg) != 1:
    fail("build.py D6 cfg anchor does not match the audited base")
new[BUILD] = new[BUILD].replace(d6_cfg, d6_cfg + " + (['--cfg','euk_g5'] if a.g5 else [])", 1)

marker = "# Mission G4: strict ELF64 parsing and process-image tests."
if "test_g5.py" in new[TEST] or marker not in new[TEST]:
    fail("test.py G4 integration anchor missing or G5 tests already wired")
new[TEST] = new[TEST].rstrip() + "\n\n# Mission G5: syscall policy, owner binding and D5 memory/return adapters.\nsubprocess.run([sys.executable, root / \"scripts/audit_g5.py\"], check=True)\nsubprocess.run([sys.executable, root / \"scripts/test_g5.py\"], check=True, env={**os.environ, \"EUK_HOST_RUSTC\": rustc})\n"

# Prepare replacement files and rollback copies before touching tracked files.
temps = {}
backups = {}
replaced = []
try:
    for path, content in new.items():
        with tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=path.parent, delete=False) as tmp:
            tmp.write(content)
            tmp.flush()
            os.fsync(tmp.fileno())
            temps[path] = Path(tmp.name)

        fd, backup_name = tempfile.mkstemp(prefix=f".{path.name}.g5-backup-", dir=path.parent)
        os.close(fd)
        backup = Path(backup_name)
        shutil.copy2(path, backup)
        backups[path] = backup

    # Branch creation happens only after every preflight and backup succeeds.
    if branch == "main":
        subprocess.run(["git", "switch", "-c", BRANCH], cwd=ROOT, check=True)
        created_branch = True

    for path, temp_path in temps.items():
        os.replace(temp_path, path)
        replaced.append(path)

    subprocess.run(["git", "diff", "--check"], cwd=ROOT, check=True)

except Exception as exc:
    rollback_errors = []

    for path in reversed(replaced):
        try:
            os.replace(backups[path], path)
        except Exception as rollback_exc:
            rollback_errors.append(f"{path}: {rollback_exc}")

    for temp_path in temps.values():
        temp_path.unlink(missing_ok=True)
    for backup in backups.values():
        backup.unlink(missing_ok=True)

    if rollback_errors:
        fail(
            f"integration failed ({exc}); ROLLBACK ALSO FAILED: "
            + "; ".join(rollback_errors)
            + f". Branch was not switched or deleted; inspect {BRANCH} immediately."
        )

    try:
        subprocess.run(["git", "diff", "--quiet", "HEAD", "--"], cwd=ROOT, check=True)
    except subprocess.CalledProcessError:
        fail(f"integration failed ({exc}); restoration could not be verified; branch retained")

    if created_branch:
        switched = subprocess.run(["git", "switch", "main"], cwd=ROOT)
        if switched.returncode != 0:
            fail(f"integration failed ({exc}); restored files but could not return to main; branch retained")
        subprocess.run(["git", "branch", "-D", BRANCH], cwd=ROOT, check=True)

    fail(f"integration or diff check failed; original integration files restored ({exc})")

for backup in backups.values():
    backup.unlink(missing_ok=True)
for temp_path in temps.values():
    temp_path.unlink(missing_ok=True)

print(f"G5 overlay installed on local branch {BRANCH} at base {BASE}.")
print(f"Installed {len(EXPECTED)} new Rust source files; modified kernel.rs, build.py and test.py.")
print("git diff --check passed. No files were staged, committed, pushed or merged.")
print("Next: python3 ExileKernel/scripts/audit_g5.py && python3 ExileKernel/scripts/test_g5.py")
