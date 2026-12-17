import React from 'react';
import { AbsoluteFill, Easing, interpolate, useCurrentFrame } from 'remotion';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { OsdPill, SceneHeadline } from '../components/LanternaUI';
import { COLORS, FONTS, glassPanelStyle, SAFE_BOTTOM } from '../theme';

const TOTAL_SECONDS = 86 * 60 + 4; // 1:26:04
const RESUME_SECONDS = 41 * 60 + 18; // 41:18

const formatMinSec = (totalSec: number) => {
  const s = Math.max(0, Math.floor(totalSec));
  const hrs = Math.floor(s / 3600);
  const mins = Math.floor((s % 3600) / 60);
  const secs = s % 60;
  if (hrs > 0) {
    return `${hrs}:${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
  }
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
};

export const Scene04Resume: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useCurrentFrame();

  const sceneIn = interpolate(frame, [0, 6], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });
  const sceneOut = interpolate(frame, [durationInFrames - 10, durationInFrames], [1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // Headline
  const headlineProgress = interpolate(frame, [4, 20], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Top-center Lanterna OSD pill: "Resumed at 41:18"
  const osdIn = interpolate(frame, [8, 20], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });
  const osdOut = interpolate(frame, [durationInFrames - 22, durationInFrames - 8], [1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // Timecode jumps from 00:00 -> 41:18 between frame 12 and 28, then ticks live!
  const jumpProgress = interpolate(frame, [12, 28], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  const liveOffsetSec = frame > 28 ? (frame - 28) / 30 : 0;
  const currentSec =
    frame <= 28 ? jumpProgress * RESUME_SECONDS : RESUME_SECONDS + liveOffsetSec;

  const progressRatio = currentSec / TOTAL_SECONDS;

  // Brief amber highlight pulse right when the jump lands at 41:18
  const landFlash = interpolate(frame, [26, 30, 50], [0, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // Timecode capsule entrance
  const capsuleIn = interpolate(frame, [6, 22], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn * sceneOut }}>
      <FilmBackdrop
        src="stills/04-desert.jpg"
        durationInFrames={durationInFrames}
        scaleFrom={1.01}
        scaleTo={1.12}
        panXFrom={0}
        panXTo={0}
        panYFrom={14}
        panYTo={-14}
        vignette={0.34}
      />

      {/* Faithful top-center OSD pill */}
      <OsdPill
        text="Resumed at 41:18"
        opacity={osdIn * osdOut}
        translateY={(1 - osdIn) * -10}
        icon={
          <svg width="18" height="18" viewBox="0 0 20 20" fill="none">
            <circle cx="10" cy="10" r="8" stroke={COLORS.amber} strokeWidth="2" />
            <path d="M10 5.5 V10 L13 12" stroke={COLORS.amber} strokeWidth="2" strokeLinecap="round" />
          </svg>
        }
      />

      {/* Editorial headline */}
      <SceneHeadline
        text="It remembers where you stopped."
        opacity={headlineProgress}
        translateY={(1 - headlineProgress) * 14}
        position="top-left"
      />

      {/* Compact floating glass timecode jump indicator (NOT a full bottom control bar) */}
      <div
        style={{
          position: 'absolute',
          bottom: SAFE_BOTTOM + 36,
          left: '50%',
          transform: `translate(-50%, ${(1 - capsuleIn) * 16}px)`,
          opacity: capsuleIn,
          ...glassPanelStyle(0.76, 18),
          padding: '20px 32px',
          width: 490,
          display: 'flex',
          flexDirection: 'column',
          gap: 14,
          borderColor:
            landFlash > 0.05
              ? `rgba(255, 212, 133, ${0.22 + landFlash * 0.65})`
              : 'rgba(255, 255, 255, 0.16)',
        }}
      >
        <div
          style={{
            display: 'flex',
            alignItems: 'baseline',
            justifyContent: 'space-between',
          }}
        >
          <span
            style={{
              fontFamily: FONTS.mono,
              fontSize: 44,
              fontWeight: 500,
              letterSpacing: '-0.02em',
              color: landFlash > 0.1 ? COLORS.amberFocus : COLORS.text,
              textShadow:
                landFlash > 0.1 ? `0 0 22px rgba(255, 212, 133, ${landFlash * 0.6})` : 'none',
            }}
          >
            {formatMinSec(currentSec)}
          </span>
          <span
            style={{
              fontFamily: FONTS.mono,
              fontSize: 19,
              color: COLORS.textMuted,
            }}
          >
            / {formatMinSec(TOTAL_SECONDS)}
          </span>
        </div>

        {/* Hairline resume track */}
        <div
          style={{
            position: 'relative',
            height: 6,
            borderRadius: 999,
            backgroundColor: 'rgba(255,255,255,0.2)',
            overflow: 'visible',
          }}
        >
          <div
            style={{
              width: `${progressRatio * 100}%`,
              height: '100%',
              borderRadius: 999,
              background: `linear-gradient(90deg, #FFFFFF 0%, ${COLORS.amber} 100%)`,
            }}
          />
          <div
            style={{
              position: 'absolute',
              left: `${progressRatio * 100}%`,
              top: '50%',
              transform: `translate(-50%, -50%) scale(${1 + landFlash * 0.35})`,
              width: 14,
              height: 14,
              borderRadius: '50%',
              backgroundColor: COLORS.cream,
              boxShadow: `0 0 14px rgba(255, 194, 99, ${0.5 + landFlash * 0.5})`,
            }}
          />
        </div>
      </div>
    </AbsoluteFill>
  );
};
