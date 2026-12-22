#!/usr/bin/env bash
# Local mirror of the EXILE kernel, quality, image and runtime pipeline.
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO"
OUT="${1:-$REPO/.ci-output}"
mkdir -p "$OUT"

need() { command -v "$1" >/dev/null 2>&1 || { echo "Missing required tool: $1" >&2; exit 2; }; }
for tool in rustc cargo rustup zig clang-format python3 gcc ld nasm cmake qemu-system-x86_64 grub-mkrescue xorriso; do need "$tool"; done

test "$(rustc +1.91.1 --version | awk '{print $2}')" = "1.91.1"
test "$(zig version)" = "0.15.2"
test -d "$(rustc +1.91.1 --print target-libdir --target x86_64-unknown-none)"
if git rev-parse --verify origin/main >/dev/null 2>&1; then
  base="$(git merge-base HEAD origin/main)"
  if [[ "$base" == "$(git rev-parse HEAD)" ]]; then base="$(git rev-parse HEAD^)"; fi
  export NEBULA_AUDIT_BASE_SHA="$base"
else
  export NEBULA_AUDIT_BASE_SHA="$(git rev-parse HEAD^)"
fi
export NEBULA_AUDIT_HEAD_SHA="$(git rev-parse HEAD)"
export NEBULA_SOURCE_STAGING=1
export NEBULA_REQUIRE_LEGACY_RETIREMENT=1
export EUK_RUSTC="$(rustup which --toolchain 1.91.1 rustc)"
export EUK_HOST_RUSTC="$EUK_RUSTC"
export EUK_SYSROOT="$(rustc +1.91.1 --print sysroot)"
export RUSTUP_TOOLCHAIN=1.91.1

echo "== Quality and architecture audits =="
python3 Nebula-Kernel/scripts/audit_legacy_retirement.py
python3 -m compileall -q Nebula-Kernel/Source/EUK/scripts Nebula-Kernel/scripts Meta/Exile
python3 Nebula-Kernel/Source/EUK/scripts/audit.py
python3 Nebula-Kernel/Source/EUK/scripts/audit_k5.py
python3 Nebula-Kernel/Source/EUK/scripts/audit_k6.py
python3 Nebula-Kernel/Source/EUK/scripts/audit_k7.py
python3 Nebula-Kernel/Source/EUK/scripts/audit_guardian_f7.py
while IFS= read -r -d '' script; do bash -n "$script"; done < <(find Nebula-Kernel Meta/Exile Toolchain -type f -name '*.sh' -print0)
cargo metadata --locked --offline --manifest-path Meta/Exile/platform/Cargo.toml --format-version 1 > "$OUT/platform-metadata.json"
git diff --check "$NEBULA_AUDIT_BASE_SHA" "$NEBULA_AUDIT_HEAD_SHA"
mapfile -t zig_files < <(git diff --name-only "$NEBULA_AUDIT_BASE_SHA" "$NEBULA_AUDIT_HEAD_SHA" -- '*.zig')
if (("${#zig_files[@]}" > 0)); then zig fmt --check "${zig_files[@]}"; fi
mapfile -t cpp_files < <(git diff --name-only "$NEBULA_AUDIT_BASE_SHA" "$NEBULA_AUDIT_HEAD_SHA" -- '*.c' '*.cc' '*.cpp' '*.cxx' '*.h' '*.hh' '*.hpp' '*.hxx')
if (("${#cpp_files[@]}" > 0)); then clang-format --dry-run --Werror "${cpp_files[@]}"; fi
python3 -I -B Meta/Exile/build/tests/test_exile_build.py
python3 -I -B Meta/Exile/validation/tests/test_exile_validate.py

echo "== EUK host/no_std and milestone regressions =="
S=Nebula-Kernel/Source/EUK/scripts
for audit in audit_k1.py audit_h1.py audit_h2.py audit_h3.py audit_h4.py audit_h5.py audit_i1.py audit_i2.py audit_k2_memory.py audit_k2_runtime.py audit_k_service.py audit_u3.py audit_u4.py audit_vm_runtime.py; do python3 "$S/$audit"; done
python3 "$S/test_a1.py"
python3 "$S/test.py"
python3 "$S/test_b_memory.py"
python3 "$S/test_b3.py"
python3 "$S/test_f4.py"
python3 "$S/test_f5.py"
python3 "$S/test_h4.py"
python3 "$S/test_h4_integration.py"
python3 "$S/test_h4_failure_recovery.py"
python3 "$S/test_h4_nostd.py"
python3 "$S/apply_h5.py"
python3 "$S/test_h5.py"
python3 "$S/test_h5_integration.py"
python3 "$S/test_h5_recovery.py"
python3 "$S/test_h5_nostd.py"
python3 "$S/test_apply_h2.py"
python3 "$S/test_h2.py"
python3 "$S/test_apply_h3.py"
python3 "$S/test_h3.py"
python3 "$S/test_u2.py"
python3 "$S/test_u3.py"
python3 "$S/test_u4.py"
python3 "$S/test_apply_u4.py"
python3 "$S/test_vm_runtime_backend.py"
for suite in test_g2.py test_g3.py test_i1.py test_apply_i1.py test_i2.py test_i2_integration.py test_j1.py test_j1_integration.py test_j2.py test_j2_integration.py test_j3.py test_j3_integration.py test_j4.py test_j4_integration.py test_j5.py test_j5_integration.py test_j5_j4_bridge.py test_k3.py test_k4.py test_k4_device_boundaries.py test_k_service.py test_k5.py test_k5_auth.py test_k5_rollback.py test_reproducible_build.py test_k6.py test_k7.py audit_guardian_f7.py test_guardian_f7.py test_nebula_scheduler.py; do python3 "$S/$suite"; done
python3 "$S/test_i1_integration.py" --regressions
python3 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-9/scripts/check_abi_conformance.py
python3 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/scripts/check_toolchain.py
python3 Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-11/scripts/check_ipc_conformance.py

echo "== OMNI Rust and Zig hosted regressions =="
for b in 7 8 9 10 11; do
  d="Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-$b"
  cargo fmt --manifest-path "$d/Cargo.toml" -- --check
  cargo clippy --manifest-path "$d/Cargo.toml" --offline --all-targets -- -D warnings
  cargo test --manifest-path "$d/Cargo.toml" --offline --locked
  cargo test --manifest-path "$d/Cargo.toml" --offline --locked --release
done
for b in 2 3 4 5 6; do (cd "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-$b" && zig build test --summary all); done
for manifest in Nebula-Kernel/Core/Scheduler/Cargo.toml Nebula-Kernel/Core/Memory/Cargo.toml Nebula-Kernel/Core/Interrupts/Cargo.toml Meta/Exile/platform/Cargo.toml; do
  if [[ "$manifest" != "Meta/Exile/platform/Cargo.toml" ]]; then cargo check --manifest-path "$manifest" --offline --locked --target x86_64-unknown-none; fi
  cargo fmt --manifest-path "$manifest" -- --check
  cargo test --manifest-path "$manifest" --offline --locked
  cargo test --manifest-path "$manifest" --offline --locked --release
done
python3 -I -B Meta/Exile/installer/tests/test_exile_disk.py

echo "== Build and verify all seven reproducible bare-metal variants =="
python3 Meta/Exile/build/exile_build.py build --out "$OUT/exile-variants" --repro
python3 Meta/Exile/build/exile_build.py verify-manifest "$OUT/exile-variants/build-manifest.json"

echo "== Build kernel acceptance image =="
bash Nebula-Kernel/build.sh --out "$OUT/kernel" --test-exit
mkdir -p "$OUT/iso-root/boot/grub"
cp "$OUT/kernel/kernel.elf" "$OUT/iso-root/boot/omni8.elf"
cp Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/boot/grub.cfg "$OUT/iso-root/boot/grub/grub.cfg"
grub-mkrescue -o "$OUT/exile-kernel-acceptance.iso" "$OUT/iso-root"
python3 Nebula-Kernel/scripts/ci_boot_iso.py \
  --iso "$OUT/exile-kernel-acceptance.iso" \
  --out "$OUT/artifact-boot" \
  --expected Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/nebula-runtime.txt

echo "== Full OMNI pc/q35 and EUK runtime acceptance =="
python3 Nebula-Kernel/Source/OMNI/scripts/acceptance.py --out "$OUT/omni-b19"
python3 "$S/boot_test.py" --output "$OUT/euk-boot"
EUK_G1_QEMU_OUTPUT="$OUT/euk-pci" python3 "$S/pci_qemu_test.py"
python3 "$S/g2_qemu_test.py" --output "$OUT/euk-g2"
EUK_U4_WORK="$OUT/euk-u4" python3 "$S/u4_qemu_test.py"
python3 "$S/test_k2_memory_qemu.py"
python3 "$S/test_k2_runtime_qemu.py"
python3 "$S/test_k3_ring3_qemu.py"

echo "EXILE local pipeline PASS. Evidence: $OUT"
