#!/usr/bin/env bash
# Installs Lanterna for the current user only (nothing outside ~/.local, no root needed).
#   install-local.sh                  build the release binary, then install
#   install-local.sh --binary <path>  install an already built binary instead of building
#   install-local.sh --uninstall      remove exactly the files this script installs
# Honours XDG_DATA_HOME (default ~/.local/share); the binary goes to ~/.local/bin.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
LINUX="$(cd "$HERE/.." && pwd)"
APP_ID=io.github.franz_89.lanterna-player
BIN_DIR="$HOME/.local/bin"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
APPS_DIR="$DATA_DIR/applications"
MIME_DIR="$DATA_DIR/mime"
ICONS_DIR="$DATA_DIR/icons/hicolor"
SIZES=(16 24 32 48 64 128 256 512)

refresh_caches() {
  # Both are optional: the desktop also finds the files without them, only a little later.
  command -v update-desktop-database >/dev/null && update-desktop-database "$APPS_DIR" || true
  command -v update-mime-database >/dev/null && update-mime-database "$MIME_DIR" 2>/dev/null || true
  command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$ICONS_DIR" 2>/dev/null || true
}

# Removes a directory only when it is empty (the per-size icon folders this script created).
prune() { rmdir "$1" 2>/dev/null || true; }

uninstall() {
  # The binary only when it is a regular file: a symlink there is the user's own and stays.
  if [ -f "$BIN_DIR/lanterna" ] && [ ! -L "$BIN_DIR/lanterna" ]; then
    rm -f "$BIN_DIR/lanterna"
  fi
  rm -f "$APPS_DIR/$APP_ID.desktop" "$MIME_DIR/packages/$APP_ID.xml"
  # Rebuild the MIME database while the packages folder still exists, so the two types disappear from it.
  command -v update-mime-database >/dev/null && [ -d "$MIME_DIR/packages" ] && update-mime-database "$MIME_DIR" 2>/dev/null || true
  prune "$MIME_DIR/packages"
  for size in "${SIZES[@]}"; do
    rm -f "$ICONS_DIR/${size}x${size}/apps/$APP_ID.png"
    prune "$ICONS_DIR/${size}x${size}/apps"
    rm -f "$ICONS_DIR/${size}x${size}/mimetypes/$APP_ID.video-360.png"
    prune "$ICONS_DIR/${size}x${size}/mimetypes"
    prune "$ICONS_DIR/${size}x${size}"
  done
  # An icon cache this script made on a theme folder it created is removed with the folder.
  if [ -z "$(find "$ICONS_DIR" -mindepth 1 -not -name icon-theme.cache 2>/dev/null | head -n1)" ]; then
    rm -f "$ICONS_DIR/icon-theme.cache"
  fi
  prune "$ICONS_DIR"
  refresh_caches
  # update-desktop-database leaves its index behind: when nothing else is registered, it goes too.
  if [ -z "$(find "$APPS_DIR" -mindepth 1 -not -name mimeinfo.cache 2>/dev/null | head -n1)" ]; then
    rm -f "$APPS_DIR/mimeinfo.cache"
  fi
  echo "Lanterna removed."
}

install_app() {
  local binary="$1"
  if [ -z "$binary" ]; then
    (cd "$LINUX" && cargo build --locked --release)
    binary="$LINUX/target/release/lanterna"
  fi
  [ -x "$binary" ] || { echo "No executable at $binary" >&2; exit 1; }

  mkdir -p "$BIN_DIR" "$APPS_DIR"
  install -m 755 "$binary" "$BIN_DIR/lanterna"
  # The launcher gets the full path: a desktop session does not always have ~/.local/bin in PATH.
  # Desktop entry quoting: the argument is double-quoted, with " ` $ \ escaped by a backslash that is
  # itself doubled (the file is read twice), and % doubled so it is not taken for a field code.
  local quoted
  quoted=$(printf '%s' "$BIN_DIR/lanterna" | sed -e 's/\\/\\\\\\\\/g' -e 's/"/\\\\"/g' -e 's/`/\\\\`/g' -e 's/\$/\\\\$/g' -e 's/%/%%/g')
  {
    grep -v '^Exec=' "$LINUX/data/$APP_ID.desktop"
    printf 'Exec="%s" %%U\n' "$quoted"
  } >"$APPS_DIR/$APP_ID.desktop"
  chmod 644 "$APPS_DIR/$APP_ID.desktop"
  mkdir -p "$MIME_DIR/packages"
  install -m 644 "$LINUX/data/$APP_ID.xml" "$MIME_DIR/packages/$APP_ID.xml"
  for size in "${SIZES[@]}"; do
    mkdir -p "$ICONS_DIR/${size}x${size}/apps"
    install -m 644 "$LINUX/data/icons/hicolor/${size}x${size}/apps/$APP_ID.png" \
      "$ICONS_DIR/${size}x${size}/apps/$APP_ID.png"
    mkdir -p "$ICONS_DIR/${size}x${size}/mimetypes"
    install -m 644 "$LINUX/data/icons/hicolor/${size}x${size}/mimetypes/$APP_ID.video-360.png" \
      "$ICONS_DIR/${size}x${size}/mimetypes/$APP_ID.video-360.png"
  done
  refresh_caches
  echo "Lanterna installed in $BIN_DIR/lanterna."
  case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) echo "Note: $BIN_DIR is not in PATH; the launcher uses the full path." ;;
  esac
}

case "${1:-}" in
  --uninstall) uninstall ;;
  --binary) [ -n "${2:-}" ] || { echo "--binary needs a path" >&2; exit 1; }; install_app "$2" ;;
  "") install_app "" ;;
  *) echo "Usage: $0 [--binary <path> | --uninstall]" >&2; exit 1 ;;
esac
