#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:-${TMPDIR:-/tmp}/nebula-userland}"
mkdir -p "$OUT"
for program in init demo service; do
    gcc -m64 -c -ffreestanding -fno-pie -fno-stack-protector -mno-red-zone \
        -Wa,--noexecstack "$ROOT/$program.S" -o "$OUT/$program.o"
    ld -nostdlib -static --build-id=none -z noexecstack -z max-page-size=4096 \
        -T "$ROOT/userland.ld" -o "$OUT/nebula-$program.elf" "$OUT/$program.o"
    file "$OUT/nebula-$program.elf"
done
sha256sum "$OUT/nebula-init.elf" "$OUT/nebula-demo.elf" "$OUT/nebula-service.elf" > "$OUT/SHA256SUMS"
echo "$OUT"
