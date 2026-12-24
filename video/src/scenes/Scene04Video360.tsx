import React from 'react';
import { AbsoluteFill, interpolate, useCurrentFrame } from 'remotion';
import { fmtClock, ramp, rampIO } from '../anim';
import { ClickRing, Cursor, SceneHeadline } from '../components/LanternaUI';
import { PanoStage } from '../components/PanoStage';
import { PlayerBar } from '../components/PlayerBar';
import { COLORS, FONTS } from '../theme';

const LENS = 440;
const HALF_W = 600; // two halves side by side make the 1200 x 675 wide view
const HALF_H = 675;
const WIN_HALF_W = 650; // the view window is 1300 x 731
const WIN_H = 731;
const CY_FLAT = 600;
const CY_WIN = 616;

// The turn: 360 degrees, a smooth start and stop, constant speed between (84.7 degrees per second at most).
const TURN_START = 56;
const TURN_FRAMES = 141;
const TURN_EASE = 13.5;
const TURN_SPEED = 360 / (TURN_FRAMES - TURN_EASE); // degrees per frame

/** Smooth-step speed ramps: the angle covered `t` frames after the start. */
const turnAngle = (t: number): number => {
  const ramp3 = (x: number) => x * x * x - (x * x * x * x) / 2;
  if (t <= 0) return 0;
  if (t < TURN_EASE) return TURN_SPEED * TURN_EASE * ramp3(t / TURN_EASE);
  if (t <= TURN_FRAMES - TURN_EASE) return TURN_SPEED * (TURN_EASE / 2 + (t - TURN_EASE));
  if (t < TURN_FRAMES) return 360 - TURN_SPEED * TURN_EASE * ramp3((TURN_FRAMES - t) / TURN_EASE);
  return 360;
};
const turnSpeed = (t: number): number => {
  const s = (x: number) => 3 * x * x - 2 * x * x * x;
  if (t <= 0 || t >= TURN_FRAMES) return 0;
  if (t < TURN_EASE) return TURN_SPEED * s(t / TURN_EASE);
  if (t > TURN_FRAMES - TURN_EASE) return TURN_SPEED * s((TURN_FRAMES - t) / TURN_EASE);
  return TURN_SPEED;
};

// The orientation sphere of the apps (core video360::orient): the world axes seen from outside.
type V3 = [number, number, number];
const seen = (yaw: number, v: V3): V3 => {
  let [x, y, z] = v;
  const a = (yaw * Math.PI) / 180;
  [x, z] = [Math.cos(a) * x - Math.sin(a) * z, Math.sin(a) * x + Math.cos(a) * z];
  return [x, y, -z];
};
const RED = '#ff6666';
const GREEN = '#6ce07a';
const BLUE = '#6ba8ff';

const OrientSphere: React.FC<{ yaw: number; cx: number; cy: number; size: number; opacity: number }> = ({ yaw, cx, cy, size, opacity }) => {
  const mid = size / 2;
  const radius = mid * 0.7;
  const at = (s: V3): [number, number] => [mid + s[0] * radius, mid - s[1] * radius];
  const ring = (point: (t: number) => V3, front: boolean, width: number, alpha: number) => {
    const n = 72;
    const parts: string[] = [];
    for (let i = 0; i < n; i++) {
      if (!front && i % 2 === 1) continue;
      const a = seen(yaw, point((i / n) * 2 * Math.PI));
      const b = seen(yaw, point(((i + 1) / n) * 2 * Math.PI));
      if ((a[2] + b[2]) * 0.5 >= 0 !== front) continue;
      const [x1, y1] = at(a);
      const [x2, y2] = at(b);
      parts.push(`M${x1.toFixed(2)} ${y1.toFixed(2)}L${x2.toFixed(2)} ${y2.toFixed(2)}`);
    }
    return <path d={parts.join('')} stroke={`rgba(255,255,255,${alpha})`} strokeWidth={width} fill="none" strokeLinecap="round" />;
  };
  const arms = (
    [
      ['x', RED, [1, 0, 0]],
      ['y', GREEN, [0, 1, 0]],
      ['z', BLUE, [0, 0, 1]],
    ] as [string, string, V3][]
  ).flatMap(([id, colour, v]) => [
    { id: `${id}+`, colour, positive: true, end: seen(yaw, v), z: id === 'z' },
    { id: `${id}-`, colour, positive: false, end: seen(yaw, [-v[0], -v[1], -v[2]]), z: false },
  ]);
  arms.sort((a, b) => a.end[2] - b.end[2]);
  const horizon = (t: number): V3 => [Math.cos(t), 0, Math.sin(t)];
  const meridian = (t: number): V3 => [0, Math.sin(t), Math.cos(t)];
  const drawArm = (a: (typeof arms)[number]) => {
    const near = Math.min(1, Math.max(0, a.end[2] * 0.5 + 0.5));
    const alpha = 0.55 + 0.45 * near;
    if (a.positive) {
      const [x, y] = at(a.end);
      return (
        <g key={a.id} opacity={alpha}>
          <line x1={mid} y1={mid} x2={x} y2={y} stroke={a.colour} strokeWidth={1.7} strokeLinecap="round" />
          <circle cx={x} cy={y} r={2 + 0.9 * near} fill={a.colour} />
        </g>
      );
    }
    const [x, y] = at([a.end[0] * 0.34, a.end[1] * 0.34, a.end[2]]);
    return <line key={a.id} x1={mid} y1={mid} x2={x} y2={y} stroke={a.colour} strokeWidth={1.2} strokeLinecap="round" opacity={0.34 * alpha} />;
  };
  // the letter stays next to the forward tip
  const zArm = arms.find((a) => a.z && a.positive)!;
  const [zx, zy] = at(zArm.end);
  const len = Math.hypot(zx - mid, zy - mid);
  const [ux, uy] = len > 4 ? [(zx - mid) / len, (zy - mid) / len] : [0.7, -0.7];
  let lx = zx + ux * 7.5;
  let ly = zy + uy * 7.5;
  const lim = mid - 8;
  const lo = Math.hypot(lx - mid, ly - mid);
  if (lo > lim) {
    lx = mid + ((lx - mid) / lo) * lim;
    ly = mid + ((ly - mid) / lo) * lim;
  }
  const rim: string[] = [];
  for (let i = 0; i < 72; i++) {
    const a = (i / 72) * 2 * Math.PI;
    rim.push(`${i ? 'L' : 'M'}${(mid + Math.cos(a) * radius).toFixed(2)} ${(mid - Math.sin(a) * radius).toFixed(2)}`);
  }
  return (
    <svg
      width={size}
      height={size}
      viewBox={`0 0 ${size} ${size}`}
      style={{ position: 'absolute', left: cx - mid, top: cy - mid, opacity, overflow: 'visible' }}
    >
      <circle cx={mid} cy={mid} r={mid} fill="rgba(12,14,20,0.62)" stroke="rgba(255,255,255,0.22)" strokeWidth={1} />
      <path d={`${rim.join('')}Z`} stroke="rgba(255,255,255,0.2)" strokeWidth={1} fill="none" />
      {ring(meridian, false, 1, 0.16)}
      {ring(horizon, false, 1, 0.3)}
      {arms.filter((a) => a.end[2] < 0).map(drawArm)}
      {ring(meridian, true, 1, 0.26)}
      {ring(horizon, true, 1.2, 0.48)}
      {arms.filter((a) => a.end[2] >= 0).map(drawArm)}
      <text x={lx} y={ly + 4} textAnchor="middle" fontFamily={FONTS.sans} fontWeight={700} fontSize={11} fill={BLUE}>
        N
      </text>
      <circle cx={mid} cy={mid} r={1.5} fill={COLORS.text} />
    </svg>
  );
};

export const Scene04Video360: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  void durationInFrames;
  const frame = useCurrentFrame();
  const sceneIn = ramp(frame, 0, 8);

  // 1. two lenses appear
  const appear = ramp(frame, 2, 14);
  // 2. they unwrap into two halves, slide together and join into the wide picture
  const morph = rampIO(frame, 16, 42);
  const join = ramp(frame, 38, 44);
  // 3. the view goes inside the sphere: the picture grows into the player window
  const enter = rampIO(frame, 44, 66);
  // 4. a drag turns it all the way round
  const yaw = turnAngle(frame - TURN_START);
  const blur = turnSpeed(frame - TURN_START) * 0.25; // a short shutter

  const w = interpolate(morph, [0, 1], [LENS, HALF_W]) + (WIN_HALF_W - HALF_W) * enter;
  const h = interpolate(morph, [0, 1], [LENS, HALF_H]) + (WIN_H - HALF_H) * enter;
  const cy = CY_FLAT + (CY_WIN - CY_FLAT) * enter;
  const gap = 40 * (1 - morph);
  const radius = interpolate(morph, [0, 1], [LENS / 2, 18]);
  const grow = 0.94 + 0.06 * appear;

  const seam = ramp(frame, 42, 48) * (1 - ramp(frame, 52, 60));

  const press = ramp(frame, 52, 55) * (1 - ramp(frame, 74, 78));
  const drag = rampIO(frame, 54, 74);
  const curX = interpolate(drag, [0, 1], [1190, 960]);
  const curOp = ramp(frame, 44, 50) * (1 - ramp(frame, 76, 84));

  const winTop = CY_WIN - WIN_H / 2;
  const winRight = 960 + WIN_HALF_W;
  const barIn = ramp(frame, 60, 72);
  const elapsed = 24 + Math.max(0, frame - TURN_START) / 30;

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn }}>
      <AbsoluteFill
        style={{ background: 'radial-gradient(ellipse 70% 62% at 50% 56%, rgba(34,38,52,0.85) 0%, rgba(11,13,19,1) 76%)' }}
      />

      <PanoStage
        cx={960}
        cy={cy}
        w={w * grow}
        h={h * grow}
        gap={gap * grow}
        radius={radius}
        join={join}
        unwrap={morph}
        enter={enter}
        yaw={yaw}
        fov={90}
        vignette={1 - morph}
        opacity={appear}
        blur={blur}
        frame={frame}
      />

      {seam > 0.01 && (
        <div
          style={{
            position: 'absolute',
            left: 960 - 3,
            top: CY_FLAT - HALF_H / 2 - 20,
            width: 6,
            height: HALF_H + 40,
            borderRadius: 3,
            background: `linear-gradient(180deg, rgba(255,235,189,0), ${COLORS.cream}, rgba(255,235,189,0))`,
            boxShadow: `0 0 40px 10px rgba(255,194,99,${0.55 * seam})`,
            opacity: seam,
          }}
        />
      )}

      <SceneHeadline text={"Raw 360 camera files,\nstitched as they play."} opacity={ramp(frame, 6, 18)} translateY={(1 - ramp(frame, 6, 18)) * 14} />

      <OrientSphere yaw={yaw} cx={winRight - 22 - 45} cy={winTop + 22 + 45} size={90} opacity={ramp(frame, 64, 74)} />

      <PlayerBar
        kind="video"
        width={960}
        scale={1.1}
        centerX={960}
        bottom={1080 - (CY_WIN + WIN_H / 2) + 22}
        opacity={barIn}
        elapsed={fmtClock(elapsed)}
        total={fmtClock(150)}
        progress={elapsed / 150}
        buffered={Math.min(1, elapsed / 150 + 0.08)}
        chapters={[0.12, 0.31, 0.47, 0.66, 0.84]}
        playing
      />

      <ClickRing x={curX} y={560} t={0} />
      <Cursor x={curX} y={560} press={press} opacity={curOp} />
    </AbsoluteFill>
  );
};
