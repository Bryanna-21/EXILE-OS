#!/usr/bin/env bash
set -euo pipefail
REPO="${1:-.}"
HERE="$(cd "$(dirname "$0")" && pwd)"
cd "$REPO"
git fetch origin main

git checkout -B fix/service-manager-clang-format-18 origin/main
git apply --index "$HERE/patches/01-fix-service-manager-clang-format-18.patch"
git commit -m "style(service-manager): apply repository clang-format 18 layout"

git checkout -B delivery/nebula-process-hardware-2026-12-25 origin/main
git apply --index "$HERE/patches/02-pr421-delivery-nebula-process-hardware.patch"
git commit -m "feat(nebula): add G5 D6 IPC handlers and runtime fixes (conflict-resolved)"

git checkout -B feat/service-manager-lifecycle-and-tests fix/service-manager-clang-format-18
git apply --index "$HERE/patches/03-feat-service-manager-lifecycle-and-tests.patch"
git commit -m "feat(service-manager): add bounded restarts, unregister, discovery, events, and unit tests"

git checkout -B feat/storage-gpt-writer-and-check origin/main
git apply --index "$HERE/patches/04-feat-storage-gpt-writer-and-check.patch"
git commit -m "feat(storage): add GPT formatter, dual-copy verifier, and primary/backup repair"

git checkout -B feat/package-manager-core origin/main
git apply --index "$HERE/patches/05-feat-package-manager-core.patch"
git commit -m "feat(pkg): add standalone epkg package manager core, SHA-256 verification, CLI, and tests"

echo "All 5 branches created locally. Push with:"
echo "  git push -u origin fix/service-manager-clang-format-18 feat/service-manager-lifecycle-and-tests feat/storage-gpt-writer-and-check feat/package-manager-core"
echo "  git push --force-with-lease origin delivery/nebula-process-hardware-2026-12-25"
