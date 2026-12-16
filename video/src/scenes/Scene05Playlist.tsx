import React from 'react';
import { AbsoluteFill, Easing, Img, interpolate, staticFile, useCurrentFrame } from 'remotion';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { OsdPill, SceneHeadline } from '../components/LanternaUI';
import { COLORS, FONTS, glassPanelStyle, SAFE_BOTTOM } from '../theme';

const PLAYLIST_FILES = [
  { name: '01_lantern.mkv', duration: '04:12', src: 'stills/01-lantern.jpg' },
  { name: '02_alpine_express.mkv', duration: '18:45', src: 'stills/02-train.jpg' },
  { name: '03_lighthouse.mkv', duration: '12:08', src: 'stills/03-lighthouse.jpg' },
  { name: '04_desert_highway.mkv', duration: '1:26:04', src: 'stills/04-desert.jpg' },
  { name: '05_golden_swell.mkv', duration: '09:34', src: 'stills/05-ocean.jpg' },
];

const SWITCH_FRAME = 68; // Highlight moves to next file & cuts to 05-ocean.jpg

export const Scene05Playlist: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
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

  // Tray slides up from below
  const trayIn = interpolate(frame, [10, 30], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Focus index transitions smoothly from card 3 (04_desert) to card 4 (05_ocean)
  const highlightStep = interpolate(frame, [52, 66], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.inOut(Easing.cubic),
  });

  const isNextPlaying = frame >= SWITCH_FRAME;

  // Brief N keycap pulse right as we advance
  const nKeyActive = interpolate(frame, [50, 56, 68, 76], [0, 1, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // Top-center OSD pill confirming the next file
  const osdOpacity = interpolate(frame, [SWITCH_FRAME, SWITCH_FRAME + 10, durationInFrames - 22, durationInFrames - 8], [0, 1, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // Subtle cut flash on switch
  const cutFlash = interpolate(frame, [SWITCH_FRAME, SWITCH_FRAME + 5], [0.16, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  const CARD_W = 248;
  const CARD_GAP = 18;
  const focusLeft = (3 + highlightStep) * (CARD_W + CARD_GAP);

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn * sceneOut }}>
      {/* Background film cuts cleanly from desert highway to crashing ocean wave */}
      {!isNextPlaying ? (
        <FilmBackdrop
          src="stills/04-desert.jpg"
          durationInFrames={SWITCH_FRAME}
          scaleFrom={1.06}
          scaleTo={1.12}
          panXFrom={0}
          panXTo={-10}
          panYFrom={-6}
          panYTo={-16}
          vignette={0.4}
        />
      ) : (
        <FilmBackdrop
          src="stills/05-ocean.jpg"
          durationInFrames={durationInFrames - SWITCH_FRAME}
          scaleFrom={1.02}
          scaleTo={1.1}
          panXFrom={14}
          panXTo={-20}
          panYFrom={6}
          panYTo={-8}
          vignette={0.36}
        />
      )}

      {cutFlash > 0.005 && (
        <AbsoluteFill
          style={{
            backgroundColor: `rgba(255, 235, 189, ${cutFlash})`,
            pointerEvents: 'none',
          }}
        />
      )}

      {/* Top-center OSD pill when next file starts */}
      <OsdPill text="Next · 05_golden_swell.mkv" opacity={osdOpacity} />

      {/* Editorial headline */}
      <SceneHeadline
        text="The folder is the playlist."
        opacity={headlineProgress}
        translateY={(1 - headlineProgress) * 14}
        position="top-left"
      />

      {/* Sliding glass folder thumbnail strip (well above the 90px safe bottom band) */}
      <div
        style={{
          position: 'absolute',
          bottom: SAFE_BOTTOM + 26,
          left: '50%',
          transform: `translate(-50%, ${(1 - trayIn) * 44}px)`,
          opacity: trayIn,
          ...glassPanelStyle(0.78, 22),
          padding: '20px 26px 24px',
          width: 1364,
          display: 'flex',
          flexDirection: 'column',
          gap: 16,
        }}
      >
        {/* Folder header bar */}
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none">
              <path
                d="M3 6.5C3 5.4 3.9 4.5 5 4.5H9.5L11.5 6.8H19C20.1 6.8 21 7.7 21 8.8V17.5C21 18.6 20.1 19.5 19 19.5H5C3.9 19.5 3 18.6 3 17.5V6.5Z"
                stroke={COLORS.amber}
                strokeWidth="1.8"
                fill="rgba(255,194,99,0.14)"
              />
            </svg>
            <span
              style={{
                fontFamily: FONTS.sans,
                fontSize: 18,
                fontWeight: 600,
                color: COLORS.text,
              }}
            >
              Cinema
            </span>
            <span
              style={{
                fontFamily: FONTS.mono,
                fontSize: 14,
                color: COLORS.textMuted,
              }}
            >
              · 5 videos
            </span>
          </div>

          {/* Subtle N / P shortcut hint */}
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <span
              style={{
                fontFamily: FONTS.sans,
                fontSize: 15,
                color: COLORS.textDim,
              }}
            >
              Next file
            </span>
            <div
              style={{
                fontFamily: FONTS.mono,
                fontSize: 14,
                fontWeight: 500,
                padding: '4px 10px',
                borderRadius: 8,
                border:
                  nKeyActive > 0.2
                    ? `1.5px solid ${COLORS.amberFocus}`
                    : '1px solid rgba(255,255,255,0.22)',
                backgroundColor:
                  nKeyActive > 0.2
                    ? `rgba(255, 194, 99, ${0.28 * nKeyActive})`
                    : 'rgba(255,255,255,0.08)',
                color: nKeyActive > 0.2 ? COLORS.cream : COLORS.text,
                transform: `scale(${1 - nKeyActive * 0.06})`,
              }}
            >
              N
            </div>
          </div>
        </div>

        {/* Row of 5 thumbnail cards with gliding amber focus ring */}
        <div
          style={{
            position: 'relative',
            display: 'flex',
            gap: CARD_GAP,
          }}
        >
          {/* Gliding amber focus frame */}
          <div
            style={{
              position: 'absolute',
              left: focusLeft - 4,
              top: -4,
              width: CARD_W + 8,
              height: 184,
              borderRadius: 16,
              border: `2.5px solid ${COLORS.amberFocus}`,
              boxShadow: '0 0 24px rgba(255, 212, 133, 0.34)',
              backgroundColor: 'rgba(255, 194, 99, 0.08)',
              pointerEvents: 'none',
              zIndex: 5,
            }}
          />

          {PLAYLIST_FILES.map((item, idx) => {
            const isActive = isNextPlaying ? idx === 4 : idx === 3;
            const isNextHighlight = !isNextPlaying && highlightStep > 0.5 && idx === 4;
            const highlighted = isActive || isNextHighlight;

            return (
              <div
                key={item.name}
                style={{
                  width: CARD_W,
                  display: 'flex',
                  flexDirection: 'column',
                  gap: 8,
                  padding: 4,
                  opacity: highlighted ? 1 : 0.72,
                }}
              >
                <div
                  style={{
                    position: 'relative',
                    width: '100%',
                    height: 136,
                    borderRadius: 11,
                    overflow: 'hidden',
                    backgroundColor: '#0A0C12',
                  }}
                >
                  <Img
                    src={staticFile(item.src)}
                    style={{
                      width: '100%',
                      height: '100%',
                      objectFit: 'cover',
                      transform: highlighted ? 'scale(1.04)' : 'scale(1)',
                    }}
                  />
                  {/* Duration badge */}
                  <div
                    style={{
                      position: 'absolute',
                      right: 8,
                      bottom: 8,
                      fontFamily: FONTS.mono,
                      fontSize: 12,
                      color: COLORS.text,
                      backgroundColor: 'rgba(11, 13, 19, 0.78)',
                      padding: '2px 7px',
                      borderRadius: 6,
                    }}
                  >
                    {item.duration}
                  </div>
                  {/* Playing / Next tag */}
                  {highlighted && (
                    <div
                      style={{
                        position: 'absolute',
                        left: 8,
                        top: 8,
                        fontFamily: FONTS.mono,
                        fontSize: 11,
                        fontWeight: 500,
                        letterSpacing: '0.05em',
                        color: COLORS.inkOnAmber,
                        backgroundColor: COLORS.amber,
                        padding: '3px 8px',
                        borderRadius: 6,
                      }}
                    >
                      {isActive ? 'PLAYING' : 'NEXT'}
                    </div>
                  )}
                </div>

                <div
                  style={{
                    fontFamily: FONTS.mono,
                    fontSize: 13,
                    color: highlighted ? COLORS.cream : COLORS.textDim,
                    whiteSpace: 'nowrap',
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                    paddingLeft: 2,
                  }}
                >
                  {item.name}
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </AbsoluteFill>
  );
};
