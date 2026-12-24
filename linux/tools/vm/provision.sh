#!/usr/bin/env bash
# Runs inside the Fedora VM (as the `lanterna` user, through ssh) once, after
# create-vm.sh. Turns the Fedora Cloud image into a GNOME Wayland desktop with
# everything needed to build and run Lanterna. Safe to run again.
set -euo pipefail

fedora=$(rpm -E %fedora)

# RPM Fusion: Fedora's own ffmpeg has no H.264/HEVC decoders.
if ! rpm -q rpmfusion-free-release >/dev/null; then
  sudo dnf install -y \
    "https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-${fedora}.noarch.rpm"
fi
if rpm -q ffmpeg-free >/dev/null 2>&1; then
  sudo dnf swap -y ffmpeg-free ffmpeg --allowerasing
fi

# GNOME desktop (Wayland), started at boot and logged in automatically:
# the account has no password, everything else goes through ssh.
sudo dnf install -y @workstation-product-environment
sudo systemctl set-default graphical.target
sudo tee /etc/gdm/custom.conf >/dev/null <<CONF
[daemon]
AutomaticLoginEnable=True
AutomaticLogin=$USER
CONF
sudo mkdir -p /etc/dconf/db/local.d
sudo tee /etc/dconf/db/local.d/00-lanterna-vm >/dev/null <<'CONF'
[org/gnome/desktop/screensaver]
lock-enabled=false
[org/gnome/desktop/session]
idle-delay=uint32 0
[org/gnome/settings-daemon/plugins/power]
sleep-inactive-ac-type='nothing'
[org/gnome/desktop/interface]
color-scheme='prefer-dark'
CONF
sudo dconf update

# Build dependencies.
sudo dnf install -y gcc gcc-c++ git rsync ffmpeg rustup \
  gtk4-devel libadwaita-devel libepoxy-devel libsecret-devel 'pkgconfig(mpv)' mpv-libs

# Rust through rustup, like on Windows and Mac.
if [ ! -x "$HOME/.cargo/bin/cargo" ]; then
  rustup-init -y --profile minimal
fi

echo "provision: done (reboot to start GNOME)"
