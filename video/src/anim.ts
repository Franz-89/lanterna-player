import { Easing, interpolate, useCurrentFrame } from 'remotion';

const cubicOut = Easing.out(Easing.cubic);
const cubicInOut = Easing.inOut(Easing.cubic);

/** Value of `from..to` over frames `a..b`, clamped, easing out by default. */
export const ramp = (
  frame: number,
  a: number,
  b: number,
  from = 0,
  to = 1,
  easing: (t: number) => number = cubicOut,
): number =>
  interpolate(frame, [a, b], [from, to], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing,
  });

export const rampIO = (frame: number, a: number, b: number, from = 0, to = 1): number =>
  ramp(frame, a, b, from, to, cubicInOut);

/** 0 -> 1 over `a..b`, hold, 1 -> 0 over `c..d`. */
export const pulse = (frame: number, a: number, b: number, c: number, d: number): number =>
  ramp(frame, a, b) * (1 - ramp(frame, c, d));

/** Piecewise path through [frame, value] points, eased between them. */
export const path = (
  frame: number,
  points: ReadonlyArray<readonly [number, number]>,
  easing: (t: number) => number = cubicInOut,
): number => {
  if (frame <= points[0][0]) return points[0][1];
  for (let i = 1; i < points.length; i++) {
    if (frame <= points[i][0]) {
      const [f0, v0] = points[i - 1];
      const [f1, v1] = points[i];
      return v0 + (v1 - v0) * easing((frame - f0) / (f1 - f0));
    }
  }
  return points[points.length - 1][1];
};

export const fmtClock = (sec: number): string => {
  const s = Math.max(0, Math.floor(sec));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`
    : `${m}:${String(r).padStart(2, '0')}`;
};

/**
 * The frame of a scene whose animation was written for `authored` frames, played over `available`
 * frames: the whole timeline runs a little faster and nothing is cut.
 */
export const useSceneFrame = (authored: number, available: number): number => useCurrentFrame() * (authored / available);
