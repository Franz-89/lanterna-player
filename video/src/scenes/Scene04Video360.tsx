import React from 'react';
import { AbsoluteFill, Img, interpolate, staticFile, useCurrentFrame } from 'remotion';
import { rampIO, ramp } from '../anim';
import { ClickRing, Cursor, SceneHeadline } from '../components/LanternaUI';
import { COLORS } from '../theme';

const STILL = 'stills/04-desert.jpg';
const LENS = 440;
const HALF_W = 600; // two halves side by side make the 1200 x 675 wide view
const HALF_H = 675;
const CY = 600;

/** One lens: a part of the still in a box that morphs from a circle to one half of the wide view. */
const Half: React.FC<{ side: 'left' | 'right'; cx: number; w: number; h: number; radius: number; scale: number; focusX: number; vignette: number }> = ({
  cx,
  w,
  h,
  radius,
  scale,
  focusX,
  vignette,
}) => (
  <div
    style={{
      position: 'absolute',
      left: cx - w / 2,
      top: CY - h / 2,
      width: w,
      height: h,
      borderRadius: radius,
      overflow: 'hidden',
      boxShadow: '0 24px 60px rgba(0,0,0,0.6)',
      border: `2px solid rgba(255,212,133,${0.5 * vignette})`,
    }}
  >
    <Img
      src={staticFile(STILL)}
      style={{
        position: 'absolute',
        left: w / 2 - focusX * scale,
        top: h / 2 - 540 * scale,
        width: 1920 * scale,
        height: 1080 * scale,
        filter: `saturate(${1 + 0.1 * vignette}) brightness(${1 - 0.18 * vignette})`,
      }}
    />
    <div
      style={{
        position: 'absolute',
        inset: 0,
        background: `radial-gradient(circle at 50% 50%, rgba(0,0,0,0) 46%, rgba(4,5,8,${0.88 * vignette}) 100%)`,
      }}
    />
  </div>
);

export const Scene04Video360: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useCurrentFrame();
  const sceneIn = ramp(frame, 0, 8);

  // 1. two lenses appear
  const appear = ramp(frame, 4, 20);
  // 2. they morph into two halves and slide together
  const morph = rampIO(frame, 26, 50);
  const gap = 40 * (1 - morph);
  const lensR = interpolate(morph, [0, 1], [LENS / 2, 18]);
  const w = interpolate(morph, [0, 1], [LENS, HALF_W]);
  const h = interpolate(morph, [0, 1], [LENS, HALF_H]);
  const scale = interpolate(morph, [0, 1], [(LENS / 1080) * 1.3, (2 * HALF_W) / 1920]);
  const lensCx = (side: -1 | 1) => 960 + side * (w / 2 + gap / 2);
  const focusL = interpolate(morph, [0, 1], [540, 480]);
  const focusR = interpolate(morph, [0, 1], [1380, 1440]);
  const vig = 1 - morph;
  const halves = frame < 52;

  // 3. one wide view; seam glow
  const seam = ramp(frame, 50, 58) * (1 - ramp(frame, 62, 74));
  // 4. it grows to the whole picture, 5. a drag turns it
  const grow = rampIO(frame, 60, 80);
  const drag = rampIO(frame, 78, 100);
  const pano = frame >= 50;
  const Px = interpolate(grow, [0, 1], [960, 700]) + 560 * drag;
  const S = interpolate(grow, [0, 1], [(2 * HALF_W) / 1920, 2]);
  const dy = interpolate(grow, [0, 1], [CY - 540, 0]);
  const insetX = interpolate(grow, [0, 1], [960 - HALF_W, 0]);
  const insetY = interpolate(grow, [0, 1], [CY - HALF_H / 2, 0]);
  const insetB = interpolate(grow, [0, 1], [1080 - (CY + HALF_H / 2), 0]);
  const insetR = interpolate(grow, [0, 1], [18, 0]);

  const curX = interpolate(drag, [0, 1], [1330, 760]);
  const curOp = ramp(frame, 68, 74) * (1 - ramp(frame, 100, 106));
  const press = ramp(frame, 74, 78) * (1 - ramp(frame, 100, 104));

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn }}>
      <AbsoluteFill
        style={{ background: 'radial-gradient(ellipse 70% 62% at 50% 56%, rgba(34,38,52,0.85) 0%, rgba(11,13,19,1) 76%)' }}
      />

      {halves && (
        <div style={{ opacity: appear, transform: `scale(${0.94 + 0.06 * appear})`, position: 'absolute', inset: 0 }}>
          <Half side="left" cx={lensCx(-1)} w={w} h={h} radius={lensR} scale={scale} focusX={focusL} vignette={vig} />
          <Half side="right" cx={lensCx(1)} w={w} h={h} radius={lensR} scale={scale} focusX={focusR} vignette={vig} />
        </div>
      )}

      {pano && (
        <AbsoluteFill
          style={{
            clipPath: `inset(${insetY}px ${insetX}px ${insetB}px ${insetX}px round ${insetR}px)`,
          }}
        >
          <Img
            src={staticFile(STILL)}
            style={{
              position: 'absolute',
              left: 960 - Px,
              top: 540 - 540 + dy,
              width: 1920,
              height: 1080,
              transform: `scale(${S})`,
              transformOrigin: `${Px}px 540px`,
            }}
          />
        </AbsoluteFill>
      )}

      {seam > 0.01 && (
        <div
          style={{
            position: 'absolute',
            left: 960 - 3,
            top: CY - HALF_H / 2 - 20,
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

      <ClickRing x={curX} y={560} t={ramp(frame, 75, 88) * 0} />
      <Cursor x={curX} y={560} press={press} opacity={curOp} />
    </AbsoluteFill>
  );
};
