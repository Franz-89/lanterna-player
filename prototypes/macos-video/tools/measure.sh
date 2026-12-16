#!/usr/bin/env bash
# Startup table: for each sample, one run with an empty shader cache (first run), then 7 warm runs with the
# two modes alternating. Prints first-run values and medians of the warm runs (ms since process start).
set -euo pipefail
cd "$(dirname "$0")/.."
SAMPLES=(../../samples/h264-1080p.mp4 ../../samples/hevc10-hdr10-2160p.mp4)
MODES=(wid render)
WARM=${WARM:-7}
CACHE="$HOME/Library/Caches/lanterna-proto"
OUT="out"; mkdir -p "$OUT"
RAW="$OUT/measure-$(date +%Y%m%d-%H%M%S).tsv"   # sample mode phase window loaded first

swift build -c release 2>&1 | grep -E "error:" || true
BIN=.build/release/macos-video

run() { # sample mode phase
  local line
  line=$(LANTERNA_TIMINGS_LOG="$PWD/timings.log" "$BIN" "$1" --mode "$2" --measure 2>/dev/null | grep '^LANTERNA_TIMING' || true)
  [ -z "$line" ] && { echo "no timing for $1 $2" >&2; return; }
  local w l f
  w=$(sed -E 's/.*"window_ms":(-?[0-9]+).*/\1/' <<<"$line")
  l=$(sed -E 's/.*"loaded_ms":(-?[0-9]+).*/\1/' <<<"$line")
  f=$(sed -E 's/.*"first_frame_ms":(-?[0-9]+).*/\1/' <<<"$line")
  printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$(basename "$1")" "$2" "$3" "$w" "$l" "$f" >> "$RAW"
}

for s in "${SAMPLES[@]}"; do
  rm -rf "$CACHE"                       # empty shader cache for the first run of each sample
  for m in "${MODES[@]}"; do rm -rf "$CACHE/$m"; run "$s" "$m" first; done
  for _ in $(seq "$WARM"); do for m in "${MODES[@]}"; do run "$s" "$m" warm; done; done
done

median() { sort -n | awk '{a[NR]=$1} END{print (NR%2)?a[(NR+1)/2]:int((a[NR/2]+a[NR/2+1])/2)}'; }
printf '%-26s %-7s %-6s %7s %7s %11s\n' sample mode run window loaded first_frame
for s in "${SAMPLES[@]}"; do
  b=$(basename "$s")
  for m in "${MODES[@]}"; do
    f=$(awk -F'\t' -v s="$b" -v m="$m" '$1==s&&$2==m&&$3=="first"{printf "%7s %7s %11s",$4,$5,$6}' "$RAW")
    printf '%-26s %-7s %-6s %s\n' "$b" "$m" first "$f"
    med() { awk -F'\t' -v s="$b" -v m="$m" -v c="$1" '$1==s&&$2==m&&$3=="warm"{print $c}' "$RAW" | median; }
    printf '%-26s %-7s %-6s %7s %7s %11s\n' "$b" "$m" "median" "$(med 4)" "$(med 5)" "$(med 6)"
  done
done
echo "raw runs: $RAW"
