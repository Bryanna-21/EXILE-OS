#!/usr/bin/env bash
# OMNI-Kernel Batch 8 verification script.
#
# Runs, in order:
#   1. required-file check
#   2. toolchain check (rustc, cargo, gcc, ld, objdump, objcopy, python3)
#   3. formatting (cargo fmt --check, plus rustfmt --check on the bare-metal kernel source)
#   4. lints (cargo clippy -D warnings; SKIPPED if clippy is not installed)
#   5. hosted tests, debug and release
#   6. kernel image builds for every variant, static image checks and assembly checks,
#      and a two-build reproducibility comparison
#   7. QEMU boot tests (scripts/qemu_test.py): reported NOT RUN / SKIPPED when QEMU or GRUB is
#      missing. A skipped boot test is never a pass.
#   8. regression: the Batch 6 Zig suite (which also builds the Batch 2-5 suites)
#   9. hygiene: whitespace, manifest (including unlisted files), no build artifacts, no
#      machine-specific paths or attribution text in the package, protected paths unmodified
#
# Exit status:
#   0  every executed check passed (checks that could not run are SKIPPED, never counted as passed)
#   1  at least one check FAILED
#   2  a REQUIRED tool is missing, so nothing could be built or tested
#
# Environment:
#   OMNI_RUSTC_EXPECTED  pinned rustc version (default 1.91.1); a mismatch is a WARN
#   OMNI8_TARGET         optional rust target (CI uses x86_64-unknown-none for boot evidence)
#   ZIG                  zig executable for the regression step (default: zig on PATH)
#   OMNI_BASE_REF        optional git ref; only this package may differ from it
#   CARGO_TARGET_DIR     hosted-test build directory (default: a temporary directory)
#   OMNI8_QEMU, OMNI8_GRUB_MKRESCUE   see scripts/qemu_test.py

set -u
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 1

EXPECTED="${OMNI_RUSTC_EXPECTED:-1.91.1}"
ZIG="${ZIG:-zig}"
pass=0; fail=0; skip=0; warn=0
ok() { printf 'PASS    %s\n' "$1"; pass=$((pass + 1)); }
bad() { printf 'FAIL    %s\n' "$1"; fail=$((fail + 1)); }
skipped() { printf 'SKIPPED %s\n' "$1"; skip=$((skip + 1)); }
warned() { printf 'WARN    %s\n' "$1"; warn=$((warn + 1)); }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$TMP/target}"
TARGET_ARGS=()
if [ -n "${OMNI8_TARGET:-}" ]; then
  TARGET_ARGS+=(--target "$OMNI8_TARGET")
  echo "kernel target: $OMNI8_TARGET"
fi

echo "== OMNI-Kernel Batch 8 verification =="
echo "root: $ROOT"

# ---- 1. required files -------------------------------------------------------
required=(
  README.md REPORT.md EXILE-OS-STATUS.md manifest.json Cargo.toml Cargo.lock
  src/lib.rs src/desc.rs src/idt.rs src/multiboot.rs src/frames.rs src/paging.rs
  src/report.rs src/selftest.rs src/timer.rs src/usermode.rs src/process.rs src/process_table.rs src/modules.rs
  kernel/main.rs kernel/nebula_runtime.rs link/linker.ld boot/grub.cfg
  arch/x86_64/boot.S arch/x86_64/isr.S arch/x86_64/probe.S
  tests/desc_tests.rs tests/idt_tests.rs tests/paging_tests.rs tests/frames_tests.rs
  tests/multiboot_tests.rs tests/timer_usermode_tests.rs tests/selftest_tests.rs
  tests/process_tests.rs tests/process_table_tests.rs
  tests/expected/base.txt tests/expected/ring3.txt tests/expected/preempt.txt tests/expected/ring3-fault.txt
  tests/expected/trap-fault.txt tests/expected/magic-fault.txt tests/expected/cpu-fault.txt
  tests/expected/native-init.txt tests/expected/native-spawn.txt tests/expected/native-supervision.txt
  tests/expected/nebula-runtime.txt tests/expected/nebula-spawn.txt tests/expected/nebula-supervision.txt
  tests/expected/nebula-graceful-stop.txt tests/expected/nebula-multi-service.txt
  tests/fixtures/omni-init.S tests/fixtures/omni-init-b16.S tests/fixtures/omni-init.ld
  tests/fixtures/omni-child.S tests/fixtures/omni-child.ld tests/fixtures/omni-init-b18.S tests/fixtures/omni-service.S
  tests/fixtures/omni-init.ld tests/fixtures/nebula-init.S tests/fixtures/nebula-init-supervision.S
  tests/fixtures/nebula-init-graceful.S tests/fixtures/nebula-init-multi.S tests/fixtures/nebula-service.S
  tests/fixtures/nebula-service-graceful.S tests/fixtures/nebula-network.S tests/fixtures/nebula-middleware.S tests/fixtures/nebula-app.S
  scripts/build.sh scripts/check_image.py scripts/check_asm.py scripts/gen_isr.py
  scripts/qemu_test.py scripts/verify.sh
  docs/AUDIT.md docs/BOOT.md docs/PROCESS-SPAWN.md docs/GDT-TSS.md docs/IDT-EXCEPTIONS.md docs/MEMORY.md
  docs/PRIVILEGE-TRANSITION.md docs/SCHEDULER.md docs/TIMER.md docs/SYSCALL.md
  docs/SECURITY.md docs/TEST-PLAN.md docs/SERVICE-SUPERVISION.md
  ../OMNI-Kernel-Batch-7/Cargo.toml ../OMNI-Kernel-Batch-7/kernel/lib.rs
  ../OMNI-Kernel-Batch-7/kernel/syscall.rs
  ../OMNI-Kernel-Batch-10/Cargo.toml ../OMNI-Kernel-Batch-10/src/lib.rs
  ../OMNI-Kernel-Batch-10/src/txmap.rs
  ../OMNI-Kernel-Batch-11/Cargo.toml ../OMNI-Kernel-Batch-11/src/lib.rs
  ../OMNI-Kernel-Batch-11/src/sys.rs
  ../OMNI-Kernel-Batch-6/build.zig ../OMNI-Kernel-Batch-6/src/tests.zig
)
missing=0
for f in "${required[@]}"; do
  if [ ! -f "$f" ]; then printf 'FAIL    missing required file: %s\n' "$f"; missing=$((missing + 1)); fi
done
if [ "$missing" -eq 0 ]; then ok "all ${#required[@]} required files present"; else fail=$((fail + 1)); fi

# ---- 2. toolchain ------------------------------------------------------------
need=0
for t in rustc cargo gcc ld objdump objcopy python3; do
  command -v "$t" >/dev/null 2>&1 || { echo "TOOL-MISSING  $t"; need=1; }
done
if [ "$need" -ne 0 ]; then
  echo "Build and test steps were NOT run. This is not a test failure."
  printf '\nSummary: %d passed, %d failed, %d skipped, %d warnings; exit 2 (required tool missing)\n' "$pass" "$fail" "$skip" "$warn"
  exit 2
fi
actual="$(rustc --version | awk '{print $2}')"
echo "rustc: $(rustc --version)"
echo "cargo: $(cargo --version)"
echo "gcc:   $(gcc --version | head -n1)"
echo "ld:    $(ld --version | head -n1)"
if [ "$actual" = "$EXPECTED" ]; then ok "rustc is the pinned $EXPECTED"
else warned "rustc is $actual, not the pinned $EXPECTED; the kernel image is built with the host-target fallback (docs/BOOT.md)"; fi
if [ "$(uname -m)" != "x86_64" ] || [ "$(uname -s)" != "Linux" ]; then
  echo "NOTE: the image build and hosted tests need Linux on x86-64; this host is $(uname -s)/$(uname -m)."
fi

# ---- 3. formatting -----------------------------------------------------------
if cargo fmt --check >"$TMP/fmt.log" 2>&1 && rustfmt --edition 2024 --check kernel/main.rs >>"$TMP/fmt.log" 2>&1; then ok "cargo fmt --check and rustfmt --check kernel/main.rs"
else bad "formatting"; cat "$TMP/fmt.log"; fi

# ---- 4. lints ----------------------------------------------------------------
if cargo clippy --version >/dev/null 2>&1; then
  if cargo clippy --offline --all-targets -- -D warnings >"$TMP/clippy.log" 2>&1; then ok "cargo clippy --all-targets -D warnings (hosted crate; kernel/main.rs is not linted)"
  else bad "cargo clippy"; cat "$TMP/clippy.log"; fi
else
  skipped "cargo clippy (clippy not installed)"
fi

# ---- 5. hosted tests ---------------------------------------------------------
for profile in debug release; do
  flag=""; [ "$profile" = release ] && flag="--release"
  if timeout 600 cargo test --offline $flag >"$TMP/test-$profile.log" 2>&1; then
    n="$(grep -E '^test result: ok\. [0-9]+ passed' "$TMP/test-$profile.log" | sed -E 's/.* ([0-9]+) passed.*/\1/' | awk '{s+=$1} END{print s}')"
    ok "cargo test ($profile): ${n:-?} passed"
  else
    bad "cargo test ($profile) (output follows)"; cat "$TMP/test-$profile.log"
  fi
done

# ---- 6. image builds and static checks ---------------------------------------
for v in base ring3 preempt ring3-fault trap-fault magic-fault cpu-fault; do
  if scripts/build.sh "${TARGET_ARGS[@]}" --variant "$v" --test-exit --out "$TMP/img-$v" >"$TMP/build-$v.log" 2>&1; then
    if [ -n "${OMNI8_TARGET:-}" ]; then ok "kernel image builds: variant $v ($OMNI8_TARGET)"; else ok "kernel image builds: variant $v (host-target fallback)"; fi
  else
    bad "kernel image build: variant $v (output follows)"; tail -n 40 "$TMP/build-$v.log"
  fi
done
for v in base ring3 preempt; do
  if [ -f "$TMP/img-$v/kernel.elf" ]; then
    if python3 -I scripts/check_image.py "$TMP/img-$v/kernel.elf" --elf32 "$TMP/img-$v/kernel32.elf" >"$TMP/image-$v.log" 2>&1
    then ok "image checks ($v): $(tail -n1 "$TMP/image-$v.log")"
    else bad "image checks ($v)"; grep '^FAIL' "$TMP/image-$v.log"; fi
    if python3 -I scripts/check_asm.py "$TMP/img-$v/kernel.elf" >"$TMP/asm-$v.log" 2>&1
    then ok "assembly checks ($v): $(tail -n1 "$TMP/asm-$v.log")"
    else bad "assembly checks ($v)"; grep '^FAIL' "$TMP/asm-$v.log"; fi
  fi
done
# reproducibility: the same inputs must give byte-identical images
if scripts/build.sh "${TARGET_ARGS[@]}" --variant base --test-exit --out "$TMP/img-base-2" >"$TMP/build-base-2.log" 2>&1 \
   && cmp -s "$TMP/img-base/kernel.elf" "$TMP/img-base-2/kernel.elf"; then
  ok "two independent builds of the base image are byte-identical"
else
  bad "two builds of the base image differ (or the second build failed)"
fi
# the non-test-exit image (what an interactive boot uses) must also build
if scripts/build.sh "${TARGET_ARGS[@]}" --variant base --out "$TMP/img-plain" >"$TMP/build-plain.log" 2>&1; then ok "kernel image builds without --test-exit"
else bad "kernel image build without --test-exit"; tail -n 20 "$TMP/build-plain.log"; fi
if scripts/build.sh "${TARGET_ARGS[@]}" --variant ring3 --profile debug --out "$TMP/img-dbg" >"$TMP/build-dbg.log" 2>&1; then ok "kernel image builds with --profile debug"
else bad "kernel image build with --profile debug"; tail -n 20 "$TMP/build-dbg.log"; fi

# ---- 7. QEMU -----------------------------------------------------------------
if python3 -I scripts/qemu_test.py --selftest >"$TMP/qself.log" 2>&1; then ok "QEMU harness self-test (transcript matcher only; boots nothing)"
else bad "QEMU harness self-test"; cat "$TMP/qself.log"; fi
python3 -I scripts/qemu_test.py --out "$TMP/qemu" >"$TMP/qemu.log" 2>&1
case $? in
  0) ok "QEMU boot tests: $(tail -n1 "$TMP/qemu.log")" ;;
  3) skipped "QEMU boot tests NOT RUN: $(head -n1 "$TMP/qemu.log")" ;;
  *) bad "QEMU boot tests (output follows)"; cat "$TMP/qemu.log" ;;
esac

# ---- 8. regression: Batches 2-6 ----------------------------------------------
if command -v "$ZIG" >/dev/null 2>&1 || [ -x "$ZIG" ]; then
  if ( cd ../OMNI-Kernel-Batch-6 && "$ZIG" build test --summary all \
        --cache-dir "$TMP/zig-cache" --global-cache-dir "$TMP/zig-global" ) >"$TMP/zig.log" 2>&1; then
    ok "Batch 2-6 regression (zig $("$ZIG" version 2>&1)): $(grep -E 'Build Summary' "$TMP/zig.log" | tail -1)"
  else
    bad "Batch 2-6 regression (output follows)"; cat "$TMP/zig.log"
  fi
else
  skipped "Batch 2-6 regression (zig not found; set ZIG=/path/to/zig)"
fi

# ---- 9. repository hygiene ---------------------------------------------------
if command -v git >/dev/null 2>&1 && git -C "$ROOT" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  if git -C "$ROOT" diff --check HEAD -- . >/dev/null 2>&1 || git -C "$ROOT" diff --check >/dev/null 2>&1; then ok "git diff --check"
  else bad "git diff --check reported whitespace problems"; fi
else
  skipped "git diff --check (not inside a git work tree)"
fi

if python3 -I - "$ROOT" <<'PY'
import json, os, subprocess, sys
root = sys.argv[1]
manifest_path = os.path.join(root, "manifest.json")
overlay_path = os.path.join(root, "..", "NEBULA-BATCH8-OVERLAY.json")
manifest = json.load(open(manifest_path, encoding="utf-8"))
overlay = json.load(open(overlay_path, encoding="utf-8"))
manifest_blob = subprocess.check_output(["git", "hash-object", "--path=manifest.json", manifest_path], text=True).strip()
if manifest_blob != overlay.get("base_manifest_git_blob_sha"):
    print("  original manifest.json blob does not match the pinned migration overlay")
    sys.exit(1)
baseline = {entry["path"] for entry in manifest["files"]}
expected = {entry["path"]: entry for entry in overlay["files"]}
if overlay.get("file_count") != len(expected):
    print("  migration overlay file_count does not match its entries")
    sys.exit(1)
missing_baseline = sorted(baseline - set(expected))
if missing_baseline:
    print("  migration overlay omits original manifest paths:", ", ".join(missing_baseline))
    sys.exit(1)
actual = set()
for directory, _, names in os.walk(root):
    for name in names:
        path = os.path.join(directory, name)
        relative = os.path.relpath(path, root).replace(os.sep, "/")
        if relative != "manifest.json":
            actual.add(relative)
bad = 0
for relative in sorted(set(expected) | actual):
    entry = expected.get(relative)
    path = os.path.join(root, relative)
    if entry is None:
        print("  not in migration overlay:", relative); bad += 1; continue
    if relative not in actual or not os.path.isfile(path):
        print("  missing:", relative); bad += 1; continue
    blob = subprocess.check_output(
        ["git", "hash-object", "--path=" + relative, path], text=True
    ).strip()
    if blob != entry["git_blob_sha"]:
        print("  Git blob mismatch:", relative); bad += 1
    blob_size = int(subprocess.check_output(["git", "cat-file", "-s", blob], text=True))
    if blob_size != entry["bytes"]:
        print("  normalized blob size mismatch:", relative); bad += 1
sys.exit(1 if bad else 0)
PY
then ok "original manifest pinned and Nebula migration overlay matches every package file"; else bad "package integrity manifest/overlay mismatch"; fi

if python3 -I - "$ROOT" <<'PY'
# No machine-specific absolute paths, AI-session links, generated-by watermarks or purple in the package.
import os, re, sys
root = sys.argv[1]
me = "scripts/verify.sh"
pats = {
    "absolute home path": re.compile("/" + "home/|/" + "Users/|/" + "root/|/" + "tmp/claude"),
    "session link": re.compile("claude" + r"\.ai/code|session" + "_0"),
    "generated-by watermark": re.compile("Generated " + "with|Co-" + "Authored"),
    "purple": re.compile(r"\bpurple\b|\bviolet\b", re.I),
}
bad = 0
for d, _, fs in os.walk(root):
    for f in fs:
        p = os.path.join(d, f)
        rel = os.path.relpath(p, root).replace(os.sep, "/")
        if rel == me:
            continue
        try:
            t = open(p, encoding="utf-8").read()
        except UnicodeDecodeError:
            continue
        for name, rx in pats.items():
            if name == "purple" and not rel.endswith((".md", ".json", ".cfg", ".txt")):
                continue
            m = rx.search(t)
            if m:
                print(f"  {name} in {rel}: {m.group(0)!r}"); bad += 1
sys.exit(1 if bad else 0)
PY
then ok "no absolute paths, session links, watermarks or purple in the package"; else bad "forbidden content found in the package"; fi

if [ -d target ] || [ -d .zig-cache ] || [ -d zig-out ] || [ -d __pycache__ ] || [ -d scripts/__pycache__ ]; then
  bad "build artifact or cache directory inside the package (target/, .zig-cache/, zig-out/, __pycache__/)"
else ok "no build artifact or cache directories in the package"; fi

if command -v git >/dev/null 2>&1 && git -C "$ROOT" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  REPO="$(git -C "$ROOT" rev-parse --show-toplevel)"
  branch_name="${GITHUB_HEAD_REF:-${GITHUB_REF_NAME:-}}"
  if [ "$branch_name" = "nebula/final-kernel-consolidation-2026-12-20" ]; then
    prot=(Kernel Documentation/OMNI-Kernel Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-2 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-3 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-4 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-5 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-6 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-7)
  else
    prot=(Kernel ExileKernel Documentation/OMNI-Kernel Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-2 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-3 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-4 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-5 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-6 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-7)
  fi
  filter_restored_docs() {
    local status="$1" restored
    if [ -n "${OMNI_RESTORED_DOCS_MANIFEST:-}" ] && [ -f "$OMNI_RESTORED_DOCS_MANIFEST" ]; then
      while IFS= read -r restored; do
        [ -n "$restored" ] || continue
        status="$(printf '%s\n' "$status" | grep -Fvx -- "?? $restored" || true)"
      done < "$OMNI_RESTORED_DOCS_MANIFEST"
    fi
    printf '%s' "$status"
  }
  dirty="$(filter_restored_docs "$(git -C "$REPO" status --porcelain --untracked-files=all -- "${prot[@]}" 2>/dev/null)")"
  if [ -z "$dirty" ]; then ok "protected Kernel/, Documentation/ and OMNI Batches 2-7 have no local modifications"
  else bad "protected paths modified:"; echo "$dirty"; fi
  if [ -n "${OMNI_BASE_REF:-}" ]; then
    if git -C "$REPO" rev-parse --verify -q "$OMNI_BASE_REF^{commit}" >/dev/null; then
      outside="$(git -C "$REPO" diff --name-only "$OMNI_BASE_REF" HEAD | grep -v '^Nebula-Kernel/Source/OMNI/' || true)"
      if [ -z "$outside" ]; then ok "diff against $OMNI_BASE_REF touches only the consolidated Nebula-Kernel/Source/OMNI/ tree"
      else bad "diff against $OMNI_BASE_REF touches other paths:"; echo "$outside"; fi
    else bad "OMNI_BASE_REF '$OMNI_BASE_REF' is not a commit"; fi
  else
    skipped "diff against a base ref (set OMNI_BASE_REF to enable)"
  fi
else
  skipped "protected-path checks (not inside a git work tree)"
fi

printf '\nSummary: %d passed, %d failed, %d skipped, %d warnings\n' "$pass" "$fail" "$skip" "$warn"
if [ "$fail" -ne 0 ]; then echo "RESULT: FAILED"; exit 1; fi
echo "RESULT: all executed checks passed"
exit 0
