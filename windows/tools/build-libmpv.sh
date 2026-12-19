#!/usr/bin/env bash
# Kept so existing instructions keep working: the build script lives in libmpv/build-libmpv.sh (also published as the
# source offer for the LGPL libmpv build). Same arguments: [--jobs N] [--clean].
exec "$(dirname "${BASH_SOURCE[0]}")/../../libmpv/build-libmpv.sh" "$@"
