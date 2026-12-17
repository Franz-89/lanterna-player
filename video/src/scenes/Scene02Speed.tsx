import React from 'react';
import { AbsoluteFill, Easing, interpolate, useCurrentFrame } from 'remotion';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { LanternMark } from '../components/LanternaUI';
import { speed } from '../data';
import { COLORS, FONTS, glassPanelStyle, SAFE_BOTTOM } from '../theme';

const CUT_FRAME = 30; // Instant hard cut to playing train footage right after double-click
const CARD_START = 62; // Speed comparison glides in cleanly as the music builds at ~6s

export const Scene02Speed: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useCurrentFrame();

  // Entrance / exit fade
  const sceneIn = interpolate(frame, [0, 8], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });
  const sceneOut = interpolate(frame, [durationInFrames - 10, durationInFrames], [1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // --- Phase 1: Double-click file icon (frames 0..29) ---
  const cursorMove = interpolate(frame, [2, 14], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });
  const cursorX = interpolate(cursorMove, [0, 1], [1160, 972]);
  const cursorY = interpolate(cursorMove, [0, 1], [700, 526]);

  // Two crisp click pulses at frames 16 and 23
  const click1 = interpolate(frame, [15, 17, 22], [0, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });
  const click2 = interpolate(frame, [22, 24, 29], [0, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });
  const tileScale = 1 - 0.035 * Math.max(click1, click2);
  const ripple1Progress = interpolate(frame, [16, 26], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });
  const ripple2Progress = interpolate(frame, [23, 30], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // --- Phase 2: Instant film playback with running timecode ---
  const isPlaying = frame >= CUT_FRAME;
  const playFrames = Math.max(0, frame - CUT_FRAME);
  const playSeconds = playFrames / 30;
  const wholeSec = Math.floor(playSeconds);
  const centis = Math.floor((playSeconds - wholeSec) * 100);
  const timecode = `00:00:${String(wholeSec).padStart(2, '0')}.${String(centis).padStart(2, '0')}`;

  // Dim backdrop smoothly when speed comparison appears
  const cardProgress = interpolate(frame, [CARD_START, CARD_START + 22], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });
  const dimOverlay = interpolate(cardProgress, [0, 1], [0.06, 0.62]);

  // Proportional bar scale (ms used ONLY for bar widths, never displayed!)
  const maxMs = Math.max(
    ...speed.rows.flatMap((r) => [r.lanternaMs, r.vlcMs]),
    1,
  );

  const footnoteText = speed.footnote.toLowerCase().startsWith('benchmark on a single pc')
    ? speed.footnote
    : `Benchmark on a single PC · ${speed.footnote}`;

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn * sceneOut }}>
      {!isPlaying ? (
        /* Phase 1: Minimal dark desktop surface with file icon getting double-clicked */
        <AbsoluteFill
          style={{
            background:
              'radial-gradient(ellipse 75% 65% at 50% 48%, rgba(26, 31, 44, 0.72) 0%, rgba(11, 13, 19, 1) 74%)',
            alignItems: 'center',
            justifyContent: 'center',
          }}
        >
          {/* Headline */}
          <div
            style={{
              position: 'absolute',
              top: 165,
              fontFamily: FONTS.sans,
              fontSize: 48,
              fontWeight: 600,
              letterSpacing: '-0.025em',
              color: COLORS.text,
            }}
          >
            Double-click. It’s playing.
          </div>

          {/* File item card */}
          <div
            style={{
              ...glassPanelStyle(0.74, 22),
              width: 390,
              padding: '26px 28px',
              display: 'flex',
              alignItems: 'center',
              gap: 22,
              transform: `scale(${tileScale})`,
              borderColor:
                click1 > 0.1 || click2 > 0.1
                  ? 'rgba(255, 212, 133, 0.75)'
                  : 'rgba(255, 255, 255, 0.18)',
              boxShadow:
                click1 > 0.1 || click2 > 0.1
                  ? '0 0 0 2px rgba(255, 212, 133, 0.45), 0 24px 56px rgba(0,0,0,0.65)'
                  : '0 22px 52px rgba(0,0,0,0.6)',
            }}
          >
            {/* Video file icon with subtle amber lantern badge */}
            <div
              style={{
                width: 66,
                height: 78,
                borderRadius: 12,
                background:
                  'linear-gradient(155deg, rgba(255,194,99,0.22) 0%, rgba(255,194,99,0.06) 100%)',
                border: '1.5px solid rgba(255,194,99,0.45)',
                display: 'flex',
                flexDirection: 'column',
                alignItems: 'center',
                justifyContent: 'center',
                flexShrink: 0,
              }}
            >
              <LanternMark size={38} glowOpacity={0.5} />
              <div
                style={{
                  marginTop: 2,
                  fontFamily: FONTS.mono,
                  fontSize: 11,
                  fontWeight: 500,
                  color: COLORS.amber,
                  letterSpacing: '0.06em',
                }}
              >
                MKV
              </div>
            </div>

            <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
              <div
                style={{
                  fontFamily: FONTS.sans,
                  fontSize: 22,
                  fontWeight: 600,
                  color: COLORS.text,
                  letterSpacing: '-0.01em',
                }}
              >
                alpine_express.mkv
              </div>
              <div
                style={{
                  fontFamily: FONTS.mono,
                  fontSize: 15,
                  color: COLORS.textMuted,
                }}
              >
                4K HDR10 · HEVC
              </div>
            </div>
          </div>

          {/* Click ripples */}
          {ripple1Progress > 0 && ripple1Progress < 1 && (
            <div
              style={{
                position: 'absolute',
                left: cursorX - 38,
                top: cursorY - 38,
                width: 76,
                height: 76,
                borderRadius: '50%',
                border: `2.5px solid ${COLORS.amberFocus}`,
                transform: `scale(${0.35 + ripple1Progress * 1.15})`,
                opacity: 1 - ripple1Progress,
              }}
            />
          )}
          {ripple2Progress > 0 && ripple2Progress < 1 && (
            <div
              style={{
                position: 'absolute',
                left: cursorX - 38,
                top: cursorY - 38,
                width: 76,
                height: 76,
                borderRadius: '50%',
                border: `2.5px solid ${COLORS.amber}`,
                transform: `scale(${0.35 + ripple2Progress * 1.35})`,
                opacity: 1 - ripple2Progress,
              }}
            />
          )}

          {/* Clean vector pointer */}
          <svg
            width="34"
            height="34"
            viewBox="0 0 28 28"
            style={{
              position: 'absolute',
              left: cursorX - 4,
              top: cursorY - 2,
              transform: `scale(${1 - 0.12 * Math.max(click1, click2)})`,
              filter: 'drop-shadow(0 4px 10px rgba(0,0,0,0.65))',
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
        </AbsoluteFill>
      ) : (
        /* Phase 2 & 3: Instant cut to playing train footage + speed comparison card */
        <AbsoluteFill>
          <FilmBackdrop
            src="stills/02-train.jpg"
            durationInFrames={durationInFrames - CUT_FRAME}
            scaleFrom={1.03}
            scaleTo={1.11}
            panXFrom={16}
            panXTo={-28}
            panYFrom={6}
            panYTo={-10}
            dimOverlay={dimOverlay}
            vignette={0.44}
          />

          {/* Top-left subtle Lanterna filename + live running timecode */}
          <div
            style={{
              position: 'absolute',
              top: 32,
              left: 44,
              display: 'flex',
              alignItems: 'center',
              gap: 16,
              opacity: interpolate(cardProgress, [0, 1], [1, 0.72]),
            }}
          >
            <span
              style={{
                fontFamily: FONTS.sans,
                fontSize: 21,
                fontWeight: 600,
                color: COLORS.text,
                textShadow: '0 2px 10px rgba(0,0,0,0.85)',
              }}
            >
              alpine_express.mkv
            </span>
            <div
              style={{
                ...glassPanelStyle(0.72, 999),
                padding: '6px 14px',
                display: 'flex',
                alignItems: 'center',
                gap: 8,
              }}
            >
              <div
                style={{
                  width: 7,
                  height: 7,
                  borderRadius: '50%',
                  backgroundColor: COLORS.amber,
                  boxShadow: `0 0 8px ${COLORS.amber}`,
                }}
              />
              <span
                style={{
                  fontFamily: FONTS.mono,
                  fontSize: 16,
                  fontWeight: 500,
                  color: COLORS.cream,
                  letterSpacing: '0.02em',
                }}
              >
                {timecode}
              </span>
            </div>
          </div>

          {/* Floating "Double-click. It's playing." moment before comparison card enters */}
          <div
            style={{
              position: 'absolute',
              bottom: SAFE_BOTTOM + 24,
              left: 72,
              opacity: interpolate(frame, [CUT_FRAME, CUT_FRAME + 8, CARD_START - 2, CARD_START + 12], [0, 1, 1, 0], {
                extrapolateLeft: 'clamp',
                extrapolateRight: 'clamp',
              }),
              fontFamily: FONTS.sans,
              fontSize: 44,
              fontWeight: 600,
              letterSpacing: '-0.025em',
              color: COLORS.text,
              textShadow: '0 4px 28px rgba(0,0,0,0.85)',
            }}
          >
            Double-click. It’s playing.
          </div>

          {/* Speed comparison glass card (all numbers read strictly from data.ts) */}
          {cardProgress > 0.005 && (
            <div
              style={{
                position: 'absolute',
                left: '50%',
                top: '47%',
                transform: `translate(-50%, calc(-50% + ${(1 - cardProgress) * 26}px)) scale(${0.96 + cardProgress * 0.04})`,
                opacity: cardProgress,
                width: 1180,
                ...glassPanelStyle(0.78, 24),
                padding: '44px 52px 36px',
                display: 'flex',
                flexDirection: 'column',
                gap: 32,
              }}
            >
              {/* Card Title */}
              <div
                style={{
                  display: 'flex',
                  alignItems: 'baseline',
                  justifyContent: 'space-between',
                }}
              >
                <div
                  style={{
                    fontFamily: FONTS.sans,
                    fontSize: 38,
                    fontWeight: 600,
                    letterSpacing: '-0.025em',
                    color: COLORS.text,
                  }}
                >
                  Double-click. It’s playing.
                </div>

                {/* Legend */}
                <div style={{ display: 'flex', alignItems: 'center', gap: 24 }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 9 }}>
                    <div
                      style={{
                        width: 14,
                        height: 14,
                        borderRadius: 4,
                        background: `linear-gradient(90deg, ${COLORS.amber}, ${COLORS.honey})`,
                      }}
                    />
                    <span style={{ fontFamily: FONTS.sans, fontSize: 17, fontWeight: 500, color: COLORS.text }}>
                      Lanterna
                    </span>
                  </div>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 9 }}>
                    <div
                      style={{
                        width: 14,
                        height: 14,
                        borderRadius: 4,
                        backgroundColor: COLORS.vlcBar,
                      }}
                    />
                    <span style={{ fontFamily: FONTS.sans, fontSize: 17, fontWeight: 500, color: COLORS.textDim }}>
                      VLC
                    </span>
                  </div>
                </div>
              </div>

              {/* Comparison rows */}
              <div style={{ display: 'flex', flexDirection: 'column', gap: 30 }}>
                {speed.rows.map((row, index) => {
                  const rowDelay = CARD_START + 10 + index * 14;
                  const barGrow = interpolate(frame, [rowDelay, rowDelay + 34], [0, 1], {
                    extrapolateLeft: 'clamp',
                    extrapolateRight: 'clamp',
                    easing: Easing.out(Easing.cubic),
                  });
                  const pctReveal = interpolate(frame, [rowDelay + 4, rowDelay + 24], [0, 1], {
                    extrapolateLeft: 'clamp',
                    extrapolateRight: 'clamp',
                    easing: Easing.out(Easing.cubic),
                  });

                  const lanternaPct = Math.max(10, (row.lanternaMs / maxMs) * 100);
                  const vlcPct = Math.max(10, (row.vlcMs / maxMs) * 100);

                  return (
                    <div
                      key={row.label}
                      style={{
                        display: 'flex',
                        flexDirection: 'column',
                        gap: 14,
                        paddingTop: index > 0 ? 22 : 4,
                        borderTop: index > 0 ? '1px solid rgba(255,255,255,0.1)' : 'none',
                      }}
                    >
                      {/* Format badge + big DM Mono percentage + headline */}
                      <div
                        style={{
                          display: 'flex',
                          alignItems: 'baseline',
                          justifyContent: 'space-between',
                          gap: 24,
                        }}
                      >
                        <div
                          style={{
                            fontFamily: FONTS.mono,
                            fontSize: 18,
                            fontWeight: 500,
                            color: COLORS.cream,
                            backgroundColor: 'rgba(255, 194, 99, 0.12)',
                            border: '1px solid rgba(255, 194, 99, 0.28)',
                            borderRadius: 10,
                            padding: '6px 14px',
                            whiteSpace: 'nowrap',
                          }}
                        >
                          {row.label}
                        </div>

                        <div
                          style={{
                            display: 'flex',
                            alignItems: 'baseline',
                            gap: 14,
                            opacity: pctReveal,
                            transform: `translateY(${(1 - pctReveal) * 8}px)`,
                          }}
                        >
                          <span
                            style={{
                              fontFamily: FONTS.mono,
                              fontSize: 56,
                              fontWeight: 500,
                              letterSpacing: '-0.03em',
                              lineHeight: 1,
                              color: COLORS.amber,
                              whiteSpace: 'nowrap',
                              textShadow: '0 0 28px rgba(255, 194, 99, 0.28)',
                            }}
                          >
                            {row.percentText}
                          </span>
                          <span
                            style={{
                              fontFamily: FONTS.sans,
                              fontSize: 23,
                              fontWeight: 500,
                              color: COLORS.text,
                              whiteSpace: 'nowrap',
                            }}
                          >
                            {speed.headline}
                          </span>
                        </div>
                      </div>

                      {/* Proportional bars (no ms numbers shown!) */}
                      <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
                        {/* Lanterna bar */}
                        <div style={{ display: 'flex', alignItems: 'center', gap: 18 }}>
                          <span
                            style={{
                              width: 96,
                              fontFamily: FONTS.sans,
                              fontSize: 17,
                              fontWeight: 600,
                              color: COLORS.text,
                              flexShrink: 0,
                            }}
                          >
                            Lanterna
                          </span>
                          <div
                            style={{
                              flex: 1,
                              height: 18,
                              borderRadius: 9,
                              backgroundColor: 'rgba(255, 255, 255, 0.06)',
                              overflow: 'hidden',
                            }}
                          >
                            <div
                              style={{
                                width: `${lanternaPct * barGrow}%`,
                                height: '100%',
                                borderRadius: 9,
                                background: `linear-gradient(90deg, ${COLORS.amber} 0%, ${COLORS.honey} 100%)`,
                                boxShadow: '0 0 18px rgba(255, 194, 99, 0.35)',
                              }}
                            />
                          </div>
                        </div>

                        {/* VLC bar */}
                        <div style={{ display: 'flex', alignItems: 'center', gap: 18 }}>
                          <span
                            style={{
                              width: 96,
                              fontFamily: FONTS.sans,
                              fontSize: 17,
                              fontWeight: 400,
                              color: COLORS.textDim,
                              flexShrink: 0,
                            }}
                          >
                            VLC
                          </span>
                          <div
                            style={{
                              flex: 1,
                              height: 18,
                              borderRadius: 9,
                              backgroundColor: 'rgba(255, 255, 255, 0.06)',
                              overflow: 'hidden',
                            }}
                          >
                            <div
                              style={{
                                width: `${vlcPct * barGrow}%`,
                                height: '100%',
                                borderRadius: 9,
                                backgroundColor: COLORS.vlcBar,
                              }}
                            />
                          </div>
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>

              {/* Footnote */}
              <div
                style={{
                  paddingTop: 14,
                  borderTop: '1px solid rgba(255,255,255,0.08)',
                  fontFamily: FONTS.sans,
                  fontSize: 16,
                  fontWeight: 400,
                  color: COLORS.textMuted,
                  letterSpacing: '0.005em',
                }}
              >
                {footnoteText}
              </div>
            </div>
          )}
        </AbsoluteFill>
      )}
    </AbsoluteFill>
  );
};
