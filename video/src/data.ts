// Launch-to-first-frame benchmark (docs/brief/bench-results.md): median of 9 runs on one PC,
// same external screen-polling method for both players. The ms values only size the bars.
export const speed = {
  rows: [
    { label: '1080p H.264', lanternaMs: 518, vlcMs: 674, percentText: '30%' },
    { label: '4K HDR10 HEVC', lanternaMs: 722, vlcMs: 953, percentText: '32%' },
  ],
  headline: 'faster to the first frame than VLC', // shown after the percentage
  footnote: 'Benchmark on a single PC (Ryzen 5 3600, Radeon RX 6700 XT, Windows 10) vs VLC 3.0.24 · launch to first frame, median of 9 runs',
};
