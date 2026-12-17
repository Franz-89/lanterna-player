import React from 'react';
import { AbsoluteFill, Easing, interpolate, useCurrentFrame } from 'remotion';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { SceneHeadline } from '../components/LanternaUI';
import { COLORS, FONTS, glassPanelStyle, SAFE_BOTTOM } from '../theme';

const AUDIO_TRACKS = [
  { id: 'ja', label: 'Japanese', detail: 'DTS-HD 5.1' },
  { id: 'en', label: 'English', detail: 'AAC 5.1', preferred: true },
  { id: 'cm', label: 'Director Commentary', detail: 'Stereo' },
];

const SUB_TRACKS = [
  { id: 'off', label: 'Off' },
  { id: 'en-forced', label: 'English (Forced)' },
  { id: 'en', label: 'English', preferred: true },
];

export const Scene03Tracks: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useCurrentFrame();

  const sceneIn = interpolate(frame, [0, 10], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });
  const sceneOut = interpolate(frame, [durationInFrames - 8, durationInFrames], [1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // Headline entrance
  const headlineProgress = interpolate(frame, [4, 22], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Glass track menu slides in from right (matching Lanterna's right-side panel motion)
  const menuProgress = interpolate(frame, [10, 30], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Auto-selection beats: Audio picks English at frame 38, Subtitles pick English at frame 68
  const audioSelected = frame >= 38;
  const audioPulse = interpolate(frame, [38, 48], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  const subSelected = frame >= 68;
  const subPulse = interpolate(frame, [68, 78], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Subtitle line fades in cleanly after subtitles are selected
  const subtitleOpacity = interpolate(frame, [78, 94], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });
  const subtitleY = interpolate(frame, [78, 94], [10, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Gentle breathing pulse on lighthouse beam
  const beamGlow = 0.22 + 0.08 * Math.sin(frame * 0.11);

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn * sceneOut }}>
      <FilmBackdrop
        src="stills/03-lighthouse.jpg"
        durationInFrames={durationInFrames}
        scaleFrom={1.02}
        scaleTo={1.095}
        panXFrom={-14}
        panXTo={18}
        panYFrom={6}
        panYTo={-10}
        vignette={0.38}
      />

      {/* Subtle warm shimmer accent aligned with the lighthouse lamp */}
      <div
        style={{
          position: 'absolute',
          left: 420,
          top: 130,
          width: 300,
          height: 300,
          borderRadius: '50%',
          background:
            'radial-gradient(circle, rgba(255,235,189,0.55) 0%, rgba(255,194,99,0.16) 40%, rgba(255,194,99,0) 75%)',
          mixBlendMode: 'screen',
          opacity: beamGlow,
          pointerEvents: 'none',
        }}
      />

      {/* Editorial headline */}
      <SceneHeadline
        text="It picks your audio and subtitles."
        opacity={headlineProgress}
        translateY={(1 - headlineProgress) * 14}
        position="top-left"
      />

      {/* Faithful Lanterna glass Tracks menu */}
      <div
        style={{
          position: 'absolute',
          right: 84,
          top: 150,
          width: 468,
          opacity: menuProgress,
          transform: `translateX(${(1 - menuProgress) * 34}px)`,
          ...glassPanelStyle(0.78, 20),
          padding: '26px 26px 24px',
          display: 'flex',
          flexDirection: 'column',
          gap: 20,
        }}
      >
        {/* Header */}
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            paddingBottom: 14,
            borderBottom: '1px solid rgba(255,255,255,0.1)',
          }}
        >
          <span
            style={{
              fontFamily: FONTS.sans,
              fontSize: 22,
              fontWeight: 600,
              color: COLORS.text,
              letterSpacing: '-0.01em',
            }}
          >
            Audio & Subtitles
          </span>
          <span
            style={{
              fontFamily: FONTS.mono,
              fontSize: 13,
              fontWeight: 500,
              color: COLORS.amber,
              backgroundColor: 'rgba(255, 194, 99, 0.14)',
              border: '1px solid rgba(255, 194, 99, 0.32)',
              borderRadius: 999,
              padding: '4px 12px',
            }}
          >
            AUTO
          </span>
        </div>

        {/* Audio Tracks Section */}
        <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
          <div
            style={{
              fontFamily: FONTS.mono,
              fontSize: 13,
              letterSpacing: '0.08em',
              color: COLORS.textMuted,
              paddingLeft: 10,
              marginBottom: 2,
            }}
          >
            AUDIO TRACK
          </div>
          {AUDIO_TRACKS.map((track) => {
            const isActive = audioSelected && Boolean(track.preferred);
            const isDefaultBefore = !audioSelected && track.id === 'ja';
            return (
              <div
                key={track.id}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  padding: '12px 14px',
                  borderRadius: 13,
                  backgroundColor: isActive
                    ? `rgba(255, 212, 133, ${0.14 * audioPulse})`
                    : isDefaultBefore
                      ? 'rgba(255, 255, 255, 0.06)'
                      : 'transparent',
                  border: isActive
                    ? `1.5px solid rgba(255, 212, 133, ${0.85 * audioPulse})`
                    : '1.5px solid transparent',
                }}
              >
                <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
                  {/* Radio / check indicator */}
                  <div
                    style={{
                      width: 18,
                      height: 18,
                      borderRadius: '50%',
                      border: isActive
                        ? `2px solid ${COLORS.amberFocus}`
                        : '1.5px solid rgba(255,255,255,0.32)',
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'center',
                    }}
                  >
                    {(isActive || isDefaultBefore) && (
                      <div
                        style={{
                          width: 8,
                          height: 8,
                          borderRadius: '50%',
                          backgroundColor: isActive ? COLORS.amberFocus : 'rgba(255,255,255,0.5)',
                          transform: `scale(${isActive ? audioPulse : 1})`,
                        }}
                      />
                    )}
                  </div>
                  <span
                    style={{
                      fontFamily: FONTS.sans,
                      fontSize: 19,
                      fontWeight: isActive ? 600 : 400,
                      color: isActive ? COLORS.text : COLORS.textDim,
                    }}
                  >
                    {track.label}
                  </span>
                </div>
                <span
                  style={{
                    fontFamily: FONTS.mono,
                    fontSize: 13,
                    color: isActive ? COLORS.cream : COLORS.textMuted,
                  }}
                >
                  {isActive ? 'Preferred' : track.detail}
                </span>
              </div>
            );
          })}
        </div>

        {/* Subtitles Section */}
        <div
          style={{
            display: 'flex',
            flexDirection: 'column',
            gap: 8,
            paddingTop: 12,
            borderTop: '1px solid rgba(255,255,255,0.1)',
          }}
        >
          <div
            style={{
              fontFamily: FONTS.mono,
              fontSize: 13,
              letterSpacing: '0.08em',
              color: COLORS.textMuted,
              paddingLeft: 10,
              marginBottom: 2,
            }}
          >
            SUBTITLES
          </div>
          {SUB_TRACKS.map((track) => {
            const isActive = subSelected && Boolean(track.preferred);
            const isDefaultBefore = !subSelected && track.id === 'off';
            return (
              <div
                key={track.id}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  padding: '12px 14px',
                  borderRadius: 13,
                  backgroundColor: isActive
                    ? `rgba(255, 212, 133, ${0.14 * subPulse})`
                    : isDefaultBefore
                      ? 'rgba(255, 255, 255, 0.06)'
                      : 'transparent',
                  border: isActive
                    ? `1.5px solid rgba(255, 212, 133, ${0.85 * subPulse})`
                    : '1.5px solid transparent',
                }}
              >
                <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
                  <div
                    style={{
                      width: 18,
                      height: 18,
                      borderRadius: '50%',
                      border: isActive
                        ? `2px solid ${COLORS.amberFocus}`
                        : '1.5px solid rgba(255,255,255,0.32)',
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'center',
                    }}
                  >
                    {(isActive || isDefaultBefore) && (
                      <div
                        style={{
                          width: 8,
                          height: 8,
                          borderRadius: '50%',
                          backgroundColor: isActive ? COLORS.amberFocus : 'rgba(255,255,255,0.5)',
                          transform: `scale(${isActive ? subPulse : 1})`,
                        }}
                      />
                    )}
                  </div>
                  <span
                    style={{
                      fontFamily: FONTS.sans,
                      fontSize: 19,
                      fontWeight: isActive ? 600 : 400,
                      color: isActive ? COLORS.text : COLORS.textDim,
                    }}
                  >
                    {track.label}
                  </span>
                </div>
                {isActive && (
                  <span
                    style={{
                      fontFamily: FONTS.mono,
                      fontSize: 13,
                      color: COLORS.cream,
                    }}
                  >
                    Selected
                  </span>
                )}
              </div>
            );
          })}
        </div>
      </div>

      {/* Bottom-center film subtitle (well above the 90px free bottom band) */}
      <div
        style={{
          position: 'absolute',
          bottom: SAFE_BOTTOM + 26,
          left: '50%',
          transform: `translate(-50%, ${subtitleY}px)`,
          opacity: subtitleOpacity,
          backgroundColor: 'rgba(8, 10, 15, 0.62)',
          backdropFilter: 'blur(8px)',
          padding: '12px 28px',
          borderRadius: 12,
          border: '1px solid rgba(255,255,255,0.08)',
          whiteSpace: 'nowrap',
        }}
      >
        <span
          style={{
            fontFamily: FONTS.sans,
            fontSize: 32,
            fontWeight: 500,
            letterSpacing: '-0.01em',
            color: '#FFFFFF',
            textShadow: '0 2px 10px rgba(0,0,0,0.9)',
          }}
        >
          Keep the lamp burning until the fog clears.
        </span>
      </div>
    </AbsoluteFill>
  );
};
