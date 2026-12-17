#!/usr/bin/env bash
# Creates the Fedora development VM for Lanterna in UTM (macOS host, Apple
# Silicon): Fedora Cloud aarch64 image + cloud-init seed (user `lanterna`,
# the Mac's ssh key), QEMU backend with an OpenGL-accelerated display.
# Then run provision.sh inside it: `vm.sh provision`.
set -euo pipefail

FEDORA=45
IMAGE_NAME="Fedora-Cloud-Base-Generic-${FEDORA}-1.4.aarch64.qcow2"
BASE_URL="https://download.fedoraproject.org/pub/fedora/linux/releases/${FEDORA}/Cloud/aarch64/images"
CHECKSUM_NAME="Fedora-Cloud-${FEDORA}-1.4-aarch64-CHECKSUM"
VM_NAME="Lanterna Linux"
DISK_SIZE=64G
MEMORY_MB=8192
CPU_CORES=6
SSH_KEY_FILE="${SSH_KEY_FILE:-$HOME/.ssh/id_ed25519.pub}"
CACHE="$HOME/Library/Caches/lanterna-vm"
HERE="$(cd "$(dirname "$0")" && pwd)"

command -v qemu-img >/dev/null || { echo "qemu-img missing: brew install qemu" >&2; exit 1; }
[ -d /Applications/UTM.app ] || { echo "UTM missing: brew install --cask utm" >&2; exit 1; }
[ -f "$SSH_KEY_FILE" ] || { echo "no ssh public key at $SSH_KEY_FILE" >&2; exit 1; }
mkdir -p "$CACHE"

# 1. Base image, checked against Fedora's signed checksum list.
if [ ! -f "$CACHE/$IMAGE_NAME" ]; then
  curl -fL -o "$CACHE/$IMAGE_NAME.part" "$BASE_URL/$IMAGE_NAME"
  mv "$CACHE/$IMAGE_NAME.part" "$CACHE/$IMAGE_NAME"
fi
curl -fsSL -o "$CACHE/$CHECKSUM_NAME" "$BASE_URL/$CHECKSUM_NAME"
expected=$(grep "SHA256 ($IMAGE_NAME)" "$CACHE/$CHECKSUM_NAME" | awk '{print $NF}' || true)
[ -n "$expected" ] || { echo "no checksum line for $IMAGE_NAME in $CACHE/$CHECKSUM_NAME" >&2; exit 1; }
actual=$(shasum -a 256 "$CACHE/$IMAGE_NAME" | awk '{print $1}')
[ "$expected" = "$actual" ] || { echo "checksum mismatch for $IMAGE_NAME" >&2; exit 1; }

# 2. VM disk: a copy of the image grown to DISK_SIZE (cloud-init grows the
#    root partition on first boot).
work="$CACHE/build"
rm -rf "$work" && mkdir -p "$work/seed"
cp "$CACHE/$IMAGE_NAME" "$work/disk.qcow2"
qemu-img resize -q "$work/disk.qcow2" "$DISK_SIZE"

# 3. cloud-init seed ISO (NoCloud, volume label `cidata`).
[ "$(grep -c . "$SSH_KEY_FILE")" -eq 1 ] || { echo "$SSH_KEY_FILE must contain exactly one non-empty line" >&2; exit 1; }
key=$(grep . "$SSH_KEY_FILE")
# The key goes through the environment: awk -v would interpret backslashes.
KEY="$key" awk '{ i = index($0, "@SSH_KEY@"); if (i) $0 = substr($0, 1, i - 1) ENVIRON["KEY"] substr($0, i + 9); print }' \
  "$HERE/user-data.in" > "$work/seed/user-data"
cp "$HERE/meta-data" "$work/seed/meta-data"
hdiutil makehybrid -quiet -iso -joliet -default-volume-name cidata \
  -o "$work/seed.iso" "$work/seed"

# 4. UTM VM (UTM copies both drives into its own bundle).
osascript - "$VM_NAME" "$work/disk.qcow2" "$work/seed.iso" "$MEMORY_MB" "$CPU_CORES" <<'OSA'
on run argv
  set vmName to item 1 of argv
  set diskFile to POSIX file (item 2 of argv)
  set seedFile to POSIX file (item 3 of argv)
  tell application "UTM"
    if exists virtual machine named vmName then error "a VM named " & vmName & " already exists"
    set vm to make new virtual machine with properties {backend:qemu, configuration:{name:vmName, architecture:"aarch64", memory:(item 4 of argv as integer), cpu cores:(item 5 of argv as integer), drives:{{source:diskFile}, {removable:true, source:seedFile}}, network interfaces:{{mode:shared}}, displays:{{hardware:"virtio-gpu-gl-pci"}}}}
    start vm
  end tell
end run
OSA
echo "VM '$VM_NAME' started; wait for it with: $HERE/vm.sh wait"
