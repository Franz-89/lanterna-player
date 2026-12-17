import React from 'react';
import { AbsoluteFill, Easing, Img, interpolate, staticFile, useCurrentFrame } from 'remotion';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { SceneHeadline } from '../components/LanternaUI';
import { COLORS, FONTS, glassPanelStyle, SAFE_BOTTOM } from '../theme';

const CHAPTERS = [
  { start: 0.0, end: 0.18, label: '01 Prologue', src: 'stills/01-lantern.jpg' },
  { start: 0.18, end: 0.40, label: '02 Crossing', src: 'stills/02-train.jpg' },
  { start: 0.40, end: 0.62, label: '03 Coastline', src: 'stills/03-lighthouse.jpg' },
  { start: 0.62, end: 0.82, label: '04 Highway', src: 'stills/04-desert.jpg' },
  { start: 0.82, end: 1.0, label: '05 Swell', src: 'stills/05-ocean.jpg' },
];

const TOTAL_SECONDS = 58 * 60 + 20; // 58:20

const formatTime = (sec: number) => {
  const s = Math.max(0, Math.floor(sec));
  const m = Math.floor(s / 60);
  const r = s % 60;
  return `${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`;
};

export const Scene06Seek: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useCurrentFrame();

  const sceneIn = interpolate(frame, [0, 8], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });
  const sceneOut = interpolate(frame, [durationInFrames - 8, durationInFrames], [1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  const headlineProgress = interpolate(frame, [4, 20], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  const barIn = interpolate(frame, [8, 26], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Played position slowly advances near 34%
  const playedRatio = interpolate(frame, [0, durationInFrames], [0.31, 0.355]);

  // Pointer smoothly scrubs across chapters 2 -> 3 -> 4 -> 5
  const pointerRatio = interpolate(frame, [16, 134], [0.22, 0.89], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.inOut(Easing.sin),
  });

  const tooltipOpacity = interpolate(frame, [14, 24, durationInFrames - 12, durationInFrames - 4], [0, 1, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  const activeChapter =
    CHAPTERS.find((c) => pointerRatio >= c.start && pointerRatio < c.end) ??
    CHAPTERS[CHAPTERS.length - 1];

  const previewTime = formatTime(pointerRatio * TOTAL_SECONDS);

  const TRACK_WIDTH = 1220;
  const TOOLTIP_WIDTH = 336;
  const pointerPx = pointerRatio * TRACK_WIDTH;
  const tooltipLeft = Math.max(
    TOOLTIP_WIDTH / 2,
    Math.min(TRACK_WIDTH - TOOLTIP_WIDTH / 2, pointerPx),
  );

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn * sceneOut }}>
      <FilmBackdrop
        src="stills/05-ocean.jpg"
        durationInFrames={durationInFrames}
        scaleFrom={1.04}
        scaleTo={1.12}
        panXFrom={-16}
        panXTo={18}
        panYFrom={-6}
        panYTo={10}
        vignette={0.44}
      />

      {/* Editorial headline */}
      <SceneHeadline
        text="Seek with chapters and previews."
        opacity={headlineProgress}
        translateY={(1 - headlineProgress) * 14}
        position="top-left"
      />

      {/* Focused seek-bar + hover-preview showcase (floating well above the 90px bottom safe band) */}
      <div
        style={{
          position: 'absolute',
          left: '50%',
          bottom: SAFE_BOTTOM + 42,
          width: TRACK_WIDTH + 88,
          transform: `translate(-50%, ${(1 - barIn) * 26}px)`,
          opacity: barIn,
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'center',
        }}
      >
        {/* Faithful Lanterna seek preview tooltip (modeled on ui/03-hover-seek.png) */}
        <div
          style={{
            position: 'relative',
            width: TRACK_WIDTH,
            height: 256,
            marginBottom: 18,
          }}
        >
          <div
            style={{
              position: 'absolute',
              left: tooltipLeft,
              bottom: 0,
              transform: `translateX(-50%) scale(${0.94 + tooltipOpacity * 0.06})`,
              opacity: tooltipOpacity,
              width: TOOLTIP_WIDTH,
              ...glassPanelStyle(0.84, 18),
              padding: 9,
              display: 'flex',
              flexDirection: 'column',
              alignItems: 'center',
              gap: 10,
            }}
          >
            {/* 16:9 preview thumbnail */}
            <div
              style={{
                width: '100%',
                height: 178,
                borderRadius: 12,
                overflow: 'hidden',
                backgroundColor: '#090B10',
                position: 'relative',
              }}
            >
              <Img
                src={staticFile(activeChapter.src)}
                style={{
                  width: '100%',
                  height: '100%',
                  objectFit: 'cover',
                  transform: `scale(${1.03 + (pointerRatio % 0.18) * 0.25})`,
                }}
              />
            </div>

            {/* Timestamp + chapter label */}
            <div
              style={{
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                gap: 12,
                paddingBottom: 4,
              }}
            >
              <span
                style={{
                  fontFamily: FONTS.mono,
                  fontSize: 19,
                  fontWeight: 500,
                  color: COLORS.text,
                  letterSpacing: '0.02em',
                }}
              >
                {previewTime}
              </span>
              <span
                style={{
                  fontFamily: FONTS.sans,
                  fontSize: 16,
                  fontWeight: 500,
                  color: COLORS.amber,
                }}
              >
                {activeChapter.label}
              </span>
            </div>
          </div>
        </div>

        {/* Focused glass seek bar capsule (NOT a full window bottom bar — purely chapter seek track) */}
        <div
          style={{
            ...glassPanelStyle(0.76, 18),
            width: TRACK_WIDTH + 88,
            padding: '24px 44px 20px',
            display: 'flex',
            flexDirection: 'column',
            gap: 14,
          }}
        >
          {/* Segmented seek track with chapter gaps */}
          <div
            style={{
              position: 'relative',
              width: TRACK_WIDTH,
              height: 10,
              display: 'flex',
              alignItems: 'center',
              gap: 6,
            }}
          >
            {CHAPTERS.map((chap) => {
              const span = chap.end - chap.start;
              const isHovered = activeChapter.label === chap.label;
              const playedFill = Math.max(
                0,
                Math.min(1, (playedRatio - chap.start) / span),
              );
              const hoverFill = Math.max(
                0,
                Math.min(1, (pointerRatio - chap.start) / span),
              );

              return (
                <div
                  key={chap.label}
                  style={{
                    flex: span,
                    height: isHovered ? 10 : 7,
                    borderRadius: 999,
                    backgroundColor: 'rgba(255, 255, 255, 0.22)',
                    position: 'relative',
                    overflow: 'hidden',
                  }}
                >
                  {/* Hover preview highlight fill */}
                  {hoverFill > 0 && (
                    <div
                      style={{
                        position: 'absolute',
                        left: 0,
                        top: 0,
                        bottom: 0,
                        width: `${hoverFill * 100}%`,
                        backgroundColor: 'rgba(255, 212, 133, 0.36)',
                      }}
                    />
                  )}
                  {/* Played white 98% fill */}
                  {playedFill > 0 && (
                    <div
                      style={{
                        position: 'absolute',
                        left: 0,
                        top: 0,
                        bottom: 0,
                        width: `${playedFill * 100}%`,
                        backgroundColor: 'rgba(255, 255, 255, 0.96)',
                      }}
                    />
                  )}
                </div>
              );
            })}

            {/* Current playback knob */}
            <div
              style={{
                position: 'absolute',
                left: playedRatio * TRACK_WIDTH,
                top: '50%',
                transform: 'translate(-50%, -50%)',
                width: 16,
                height: 16,
                borderRadius: '50%',
                backgroundColor: '#FFFFFF',
                boxShadow: '0 2px 10px rgba(0,0,0,0.6)',
              }}
            />

            {/* Hover scrub indicator dot + pointer */}
            <div
              style={{
                position: 'absolute',
                left: pointerPx,
                top: '50%',
                transform: 'translate(-50%, -50%)',
                width: 14,
                height: 14,
                borderRadius: '50%',
                backgroundColor: COLORS.amberFocus,
                boxShadow: `0 0 14px ${COLORS.amber}`,
                opacity: tooltipOpacity,
              }}
            />
            <svg
              width="28"
              height="28"
              viewBox="0 0 28 28"
              style={{
                position: 'absolute',
                left: pointerPx - 3,
                top: 10,
                opacity: tooltipOpacity,
                filter: 'drop-shadow(0 4px 8px rgba(0,0,0,0.7))',
              }}
            >
              <path
                d="M4 2 L4 22 L9.8 16.8 L14 25 L17.2 23.4 L13 15.2 L20.5 15.2 Z"
                fill="#FFFFFF"
                stroke="#0B0D13"
                strokeWidth="1.6"
                strokeLinejoin="round"
              />
            </svg>
          </div>

          {/* Chapter labels aligned under each segment */}
          <div
            style={{
              display: 'flex',
              width: TRACK_WIDTH,
              gap: 6,
              paddingTop: 2,
            }}
          >
            {CHAPTERS.map((chap) => {
              const span = chap.end - chap.start;
              const isHovered = activeChapter.label === chap.label;
              return (
                <div
                  key={chap.label}
                  style={{
                    flex: span,
                    fontFamily: FONTS.mono,
                    fontSize: 13,
                    color: isHovered ? COLORS.amberFocus : COLORS.textMuted,
                    whiteSpace: 'nowrap',
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                  }}
                >
                  {chap.label}
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </AbsoluteFill>
  );
};
