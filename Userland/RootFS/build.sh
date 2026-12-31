#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:-${TMPDIR:-/tmp}/nebula-rootfs}"
mkdir -p "$OUT"
for tool in sfdisk mformat mmd mcopy mdir sha256sum gcc ld; do
    command -v "$tool" >/dev/null 2>&1 || { echo "missing required tool: $tool" >&2; exit 2; }
done
IMAGE="$OUT/nebula-rootfs.img"
rm -f "$IMAGE"
truncate -s 128M "$IMAGE"
printf 'label: dos\nunit: sectors\nstart=2048, type=c\n' | sfdisk "$IMAGE" >/dev/null
VOLUME="${IMAGE}@@1048576"
mformat -i "$VOLUME" -F ::
mmd -i "$VOLUME" ::/etc ::/etc/services ::/bin ::/sbin ::/var
# Build a small static ELF64 user program and install it on the actual FAT32 root volume.
BOOT="$ROOT/../Boot"
gcc -m64 -c -ffreestanding -fno-pie -fno-stack-protector -mno-red-zone -Wa,--noexecstack "$BOOT/demo.S" -o "$OUT/nebula-demo.o"
ld -nostdlib -static --build-id=none -z noexecstack -z max-page-size=4096 -T "$BOOT/userland.ld" -o "$OUT/nebula-demo.elf" "$OUT/nebula-demo.o"
# Build the native service payload as a filesystem-resident static ELF as well.
gcc -m64 -c -ffreestanding -fno-pie -fno-stack-protector -mno-red-zone -Wa,--noexecstack "$BOOT/service.S" -o "$OUT/nebula-service.o"
ld -nostdlib -static --build-id=none -z noexecstack -z max-page-size=4096 -T "$BOOT/userland.ld" -o "$OUT/nebula-service.elf" "$OUT/nebula-service.o"
# Build the trusted PID-1-launched background service manager.
gcc -m64 -c -ffreestanding -fno-pie -fno-stack-protector -mno-red-zone -Wa,--noexecstack "$BOOT/service-manager.S" -o "$OUT/nebula-service-manager.o"
ld -nostdlib -static --build-id=none -z noexecstack -z max-page-size=4096 -T "$BOOT/userland.ld" -o "$OUT/nebula-service-manager.elf" "$OUT/nebula-service-manager.o"
mcopy -i "$VOLUME" "$OUT/nebula-demo.elf" ::/bin/DEMO.ELF
mcopy -i "$VOLUME" "$OUT/nebula-service.elf" ::/bin/OMNI-SERVICE.ELF
mcopy -i "$VOLUME" "$OUT/nebula-service-manager.elf" ::/sbin/SERVICE-MANAGER.ELF
mcopy -i "$VOLUME" "$ROOT/etc/os-release" ::/etc/os-release
mcopy -i "$VOLUME" "$ROOT/etc/services/omni-service.conf" ::/etc/services/omni-service.conf
mcopy -i "$VOLUME" "$ROOT/etc/services/telemetry.conf" ::/etc/services/telemetry.conf
: > "$OUT/nebula-persistence-seed"
mcopy -i "$VOLUME" "$OUT/nebula-persistence-seed" ::/var/NEBULA.TXT
# Stable 8.3 probe alias for the first kernel FAT32 reader; contents are identical.
mcopy -i "$VOLUME" "$ROOT/etc/os-release" ::/etc/OSREL.TXT
mcopy -i "$VOLUME" "$ROOT/etc/fstab" ::/etc/fstab
mcopy -i "$VOLUME" "$ROOT/etc/motd" ::/etc/motd
# Long-name fixture verifies the native kernel's VFAT lookup path.
mcopy -i "$VOLUME" "$ROOT/etc/motd" ::/etc/nebula-long-filename-proof.txt
mcopy -i "$VOLUME" "$ROOT/bin/README" ::/bin/README
mcopy -i "$VOLUME" "$ROOT/sbin/README" ::/sbin/README
mcopy -i "$VOLUME" "$ROOT/var/README" ::/var/README
mdir -i "$VOLUME" ::/
sha256sum "$IMAGE" > "$OUT/SHA256SUMS"
cat > "$OUT/rootfs-manifest.json" <<'JSON'
{
  "artifact": "nebula-rootfs.img",
  "format": "MBR + FAT32",
  "partition": 1,
  "partition_start_lba": 2048,
  "partition_type": "0x0c",
  "filesystem": "FAT32",
  "filesystem_writable": true,
  "contents": ["/etc/os-release", "/etc/services/omni-service.conf", "/etc/services/telemetry.conf", "/etc/OSREL.TXT", "/etc/fstab", "/etc/motd", "/etc/nebula-long-filename-proof.txt", "/bin/README", "/bin/DEMO.ELF", "/bin/OMNI-SERVICE.ELF", "/sbin/SERVICE-MANAGER.ELF", "/sbin/README", "/var/README", "/var/NEBULA.TXT"],
  "kernel_mount_integration": false,
  "installable_os": false,
  "status": "disk-rootfs-image-built"
}
JSON
echo "$OUT"
