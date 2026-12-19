#!/usr/bin/env bash
# Build a GPG-signed static Flatpak repository from the Flatpak bundles of a
# Lanterna release, plus the .flatpakrepo / .flatpakref files users install from.
#
# Usage:
#   build-repo.sh --bundles DIR --out DIR --url BASE_URL --key-id FINGERPRINT \
#                 --public-key FILE [--gpg-homedir DIR] [--verify]
#
#   --bundles      directory with Lanterna-<version>-<arch>.flatpak files
#   --out          output directory (gets repo/, *.flatpakrepo, *.flatpakref, lanterna-repo.gpg)
#   --url          public base URL, e.g. https://lanternaplayer.com/flatpak
#   --key-id       fingerprint of the GPG signing key (must be in the homedir)
#   --public-key   committed binary public key (linux/flatpak/lanterna-repo.gpg)
#   --gpg-homedir  GPG homedir holding the secret key (default: $GNUPGHOME or ~/.gnupg)
#   --verify       check signatures the way a user's flatpak would (throwaway install)
#
# Exit codes: 0 ok, 1 failure, 2 usage error,
#             3 no *.flatpak bundles found (caller should skip the repository).
set -euo pipefail

APP_ID="io.github.franz_89.lanterna-player"
BRANCH="stable"
HOMEPAGE="https://lanternaplayer.com/"

usage() {
  sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 2
}
die() { echo "error: $*" >&2; exit 1; }

for cmd in flatpak ostree gpg base64; do
  command -v "$cmd" >/dev/null 2>&1 || die "required command not found: $cmd"
done

BUNDLES="" OUT="" BASE="" KEY="" PUBKEY="" GPG_HOME="${GNUPGHOME:-$HOME/.gnupg}" VERIFY=0
while [ $# -gt 0 ]; do
  case "$1" in
    --bundles) BUNDLES="${2:-}"; shift 2 ;;
    --out) OUT="${2:-}"; shift 2 ;;
    --url) BASE="${2:-}"; shift 2 ;;
    --key-id) KEY="${2:-}"; shift 2 ;;
    --public-key) PUBKEY="${2:-}"; shift 2 ;;
    --gpg-homedir) GPG_HOME="${2:-}"; shift 2 ;;
    --verify) VERIFY=1; shift ;;
    -h|--help) usage ;;
    *) echo "unknown argument: $1" >&2; usage ;;
  esac
done
for v in BUNDLES OUT BASE KEY PUBKEY; do
  [ -n "${!v}" ] || { echo "missing required option for $v" >&2; usage; }
done
[ -d "$BUNDLES" ] || die "bundles directory not found: $BUNDLES"
[ -f "$PUBKEY" ] || die "public key not found: $PUBKEY"
BASE="${BASE%/}"

shopt -s nullglob
bundles=("$BUNDLES"/*.flatpak)
shopt -u nullglob
if [ ${#bundles[@]} -eq 0 ]; then
  echo "No .flatpak bundles in $BUNDLES: skipping the Flatpak repository."
  exit 3
fi

# The signing key must be in the homedir, and the committed public key must be its twin.
KEY_UP="$(printf '%s' "$KEY" | tr -d ' ' | tr '[:lower:]' '[:upper:]')"
gpg --homedir "$GPG_HOME" --list-secret-keys --with-colons 2>/dev/null \
  | awk -F: '$1=="fpr"{print $10}' | grep -qx "$KEY_UP" \
  || die "secret key $KEY_UP not found in $GPG_HOME"
gpg --show-keys --with-colons "$PUBKEY" | awk -F: '$1=="fpr"{print $10}' | grep -qx "$KEY_UP" \
  || die "$PUBKEY does not contain key $KEY_UP"

TMPS=()
cleanup() { [ ${#TMPS[@]} -eq 0 ] || rm -rf "${TMPS[@]}"; }
trap cleanup EXIT

mkdir -p "$OUT"
REPO="$OUT/repo"
if [ -e "$REPO" ] && [ -n "$(ls -A "$REPO" 2>/dev/null)" ]; then
  die "$REPO already exists and is not empty (the repository is rebuilt from scratch)"
fi
ostree init --mode=archive-z2 --repo="$REPO"

for b in "${bundles[@]}"; do
  echo "Importing $(basename "$b")"
  flatpak build-import-bundle --gpg-sign="$KEY" --gpg-homedir="$GPG_HOME" \
    --no-update-summary "$REPO" "$b"
done

flatpak build-update-repo --gpg-sign="$KEY" --gpg-homedir="$GPG_HOME" \
  --title="Lanterna" --homepage="$HOMEPAGE" --default-branch="$BRANCH" --prune "$REPO"

refs="$(ostree refs --repo="$REPO")"
echo "$refs"
ARCHES=()
for b in "${bundles[@]}"; do
  name="$(basename "$b" .flatpak)"
  arch="${name##*-}"
  ARCHES+=("$arch")
  echo "$refs" | grep -qx "app/$APP_ID/$arch/$BRANCH" \
    || die "ref app/$APP_ID/$arch/$BRANCH missing from the repository (from $(basename "$b"))"
done
echo "$refs" | grep -q '^appstream' || die "no appstream refs generated"

GPGKEY="$(base64 -w0 < "$PUBKEY")"
cat > "$OUT/lanterna.flatpakrepo" <<EOF
[Flatpak Repo]
Title=Lanterna
Url=$BASE/repo/
Homepage=$HOMEPAGE
Comment=Lanterna video and music player
GPGKey=$GPGKEY
EOF
cat > "$OUT/lanterna-player.flatpakref" <<EOF
[Flatpak Ref]
Name=$APP_ID
Branch=$BRANCH
Title=Lanterna
Url=$BASE/repo/
SuggestRemoteName=lanterna
Homepage=$HOMEPAGE
RuntimeRepo=https://dl.flathub.org/repo/flathub.flatpakrepo
IsRuntime=false
GPGKey=$GPGKEY
EOF
cp "$PUBKEY" "$OUT/lanterna-repo.gpg"

if [ "$VERIFY" -eq 1 ]; then
  echo "Verifying signatures in a throwaway Flatpak installation"
  FPDIR="$(mktemp -d)"; WRONG_HOME="$(mktemp -d)"
  TMPS+=("$FPDIR" "$WRONG_HOME")
  export FLATPAK_USER_DIR="$FPDIR"
  URL="file://$(realpath "$REPO")"

  flatpak remote-add --user --gpg-import="$PUBKEY" lanterna-test "$URL"
  for arch in "${ARCHES[@]}"; do
    flatpak remote-info --user --arch="$arch" lanterna-test "$APP_ID//$BRANCH" >/dev/null \
      || die "remote-info failed for $arch with the right key"
    echo "  ok: $arch verifies with the repository key"
  done

  # Negative check: a different key must be rejected.
  chmod 700 "$WRONG_HOME"
  gpg --homedir "$WRONG_HOME" --batch --passphrase '' \
    --quick-gen-key 'test <test@invalid>' rsa2048 sign never 2>/dev/null
  gpg --homedir "$WRONG_HOME" --export > "$WRONG_HOME/wrong.gpg"
  # flatpak checks the signed summary already when the remote is added, so the
  # rejection can come from remote-add or, failing that, from remote-info.
  if flatpak remote-add --user --gpg-import="$WRONG_HOME/wrong.gpg" lanterna-wrongkey "$URL" >/dev/null 2>&1 &&
     flatpak remote-info --user --arch="${ARCHES[0]}" lanterna-wrongkey "$APP_ID//$BRANCH" >/dev/null 2>&1; then
    die "verification is not effective: a wrong key was accepted"
  fi
  echo "  ok: a wrong key is rejected"

  # Real install, only for the runner's own architecture.
  native="$(flatpak --default-arch)"
  for arch in "${ARCHES[@]}"; do
    [ "$arch" = "$native" ] || continue
    if err="$(flatpak install --user --noninteractive --no-deps lanterna-test "$APP_ID//$BRANCH" 2>&1)"; then
      echo "  ok: installed $APP_ID ($native)"
    elif echo "$err" | grep -qiE 'runtime|requires'; then
      echo "warning: install skipped, runtime missing: $(echo "$err" | tail -n 1)" >&2
    else
      echo "$err" >&2
      die "install failed for $native"
    fi
  done
fi

echo
echo "Flatpak repository ready"
echo "  refs:"; echo "$refs" | sed 's/^/    /'
echo "  size: $(du -sh "$REPO" | cut -f1)"
echo "  $OUT/lanterna.flatpakrepo"
echo "  $OUT/lanterna-player.flatpakref"
