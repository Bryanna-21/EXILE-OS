#!/usr/bin/env bash
# Nebula Kernel's single public build entry point.
#
# Transitional integration boundary:
# - Batch 8 remains the only currently bootable image candidate.
# - EUK sources remain preserved and are not silently linked as a second kernel.
# - Subsystem migration will replace this delegate only after interfaces and runtime
#   acceptance are reconciled. Do not invoke the legacy OMNI path from top-level builds.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OMNI_ENTRY="$ROOT/Source/OMNI/build.sh"

if [[ ! -x "$OMNI_ENTRY" ]]; then
    echo "Nebula build: staged x86-64 boot implementation is missing: $OMNI_ENTRY" >&2
    exit 2
fi

exec "$OMNI_ENTRY" "$@"
