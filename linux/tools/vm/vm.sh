#!/usr/bin/env bash
# Everyday commands for the Lanterna Linux VM, run from the Mac.
#   vm.sh ip                 VM address (from UTM, through the guest agent)
#   vm.sh wait               wait until ssh answers
#   vm.sh ssh [cmd...]       shell or command in the VM
#   vm.sh provision          run provision.sh in the VM, then reboot it
#   vm.sh sync               copy the repository to ~/lanterna in the VM (LANTERNA_VM_DIR to change it)
#   vm.sh run <cmd...>       sync, then run a command in ~/lanterna
#   vm.sh gui <cmd...>       sync, then run a command inside the GNOME session
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../../.." && pwd)"
VM_NAME="Lanterna Linux"
UTMCTL=/Applications/UTM.app/Contents/MacOS/utmctl
VM_USER=lanterna
# Folder in the VM home that receives the repository; another value lets a second checkout (a git
# worktree) build and test next to the first without overwriting it.
VM_DIR=${LANTERNA_VM_DIR:-lanterna}
SSH_OPTS=(-o StrictHostKeyChecking=accept-new -o UserKnownHostsFile="$HOME/.ssh/known_hosts_lanterna_vm" -o ConnectTimeout=5 -o LogLevel=ERROR)

vm_ip() {
  # Reported by the QEMU guest agent inside the VM; first IPv4 address.
  "$UTMCTL" ip-address "$VM_NAME" 2>/dev/null | grep -m1 -E '^[0-9]+(\.[0-9]+){3}$' || true
}

need_ip() {
  local ip; ip=$(vm_ip)
  [ -n "$ip" ] || { echo "VM address not found (is the VM running?)" >&2; exit 1; }
  echo "$ip"
}

vm_ssh() { local ip; ip=$(need_ip); ssh "${SSH_OPTS[@]}" "$VM_USER@$ip" "$@"; }

# samples/ is generated (tools/make-samples.sh, git-ignored) and lives in the VM, so a sync neither
# copies nor deletes it.
vm_sync() {
  local ip; ip=$(need_ip)
  rsync -a --delete -e "ssh ${SSH_OPTS[*]}" \
    --exclude target/ --exclude .claude/ --exclude macos/.build/ --exclude macos/build/ \
    --exclude samples/ \
    "$REPO/" "$VM_USER@$ip:$VM_DIR/"
}

# Fedora's libmpv, which the core tests do not look for on their own.
MPV_ENV='export LANTERNA_MPV_DLL=/usr/lib64/libmpv.so.2;'

# Environment of the auto-logged-in GNOME session (uid 1000), for GUI runs.
GUI_ENV='export XDG_RUNTIME_DIR=/run/user/$(id -u) WAYLAND_DISPLAY=wayland-0 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus;'

case "${1:-}" in
  ip) need_ip ;;
  wait)
    for _ in $(seq 1 120); do
      if [ -n "$(vm_ip)" ] && vm_ssh true 2>/dev/null; then echo "VM ready at $(vm_ip)"; exit 0; fi
      sleep 5
    done
    echo "VM not reachable after 10 minutes" >&2; exit 1 ;;
  ssh) shift; vm_ssh "$@" ;;
  provision)
    vm_ssh 'bash -s' < "$HERE/provision.sh"
    vm_ssh 'sudo systemctl reboot' || true ;;
  sync) vm_sync ;;
  run) shift; vm_sync; vm_ssh "source ~/.cargo/env; $MPV_ENV cd ~/$VM_DIR && $*" ;;
  gui) shift; vm_sync; vm_ssh "source ~/.cargo/env; $MPV_ENV $GUI_ENV cd ~/$VM_DIR && $*" ;;
  *) sed -n '2,10p' "$0"; exit 1 ;;
esac
