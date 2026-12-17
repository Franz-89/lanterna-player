import React from 'react';
import { AbsoluteFill, Easing, interpolate, useCurrentFrame } from 'remotion';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { DustParticles, LanternMark } from '../components/LanternaUI';
import { COLORS, FONTS } from '../theme';

export const Scene01Intro: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useCurrentFrame();

  // Darkness -> warm reveal of the magic lantern still
  const filmOpacity = interpolate(frame, [6, 44], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Sweeping warm light beam from the lantern lens across the right half
  const beamProgress = interpolate(frame, [10, 62], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  const beamPulse = 0.88 + 0.12 * Math.sin(frame * 0.14);

  // Wordmark resolves inside the beam
  const logoOpacity = interpolate(frame, [34, 62], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });
  const logoY = interpolate(frame, [34, 64], [18, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });
  const logoTracking = interpolate(frame, [34, 72], [0.06, -0.02], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Tagline follows cleanly
  const lineOpacity = interpolate(frame, [56, 82], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });
  const lineY = interpolate(frame, [56, 84], [14, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Fade out smoothly at end of scene
  const outOpacity = interpolate(frame, [durationInFrames - 10, durationInFrames], [1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  const beamEndX = interpolate(beamProgress, [0, 1], [820, 1980]);

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: outOpacity }}>
      {/* Living magic lantern film still */}
      <AbsoluteFill style={{ opacity: filmOpacity }}>
        <FilmBackdrop
          src="stills/01-lantern.jpg"
          durationInFrames={durationInFrames}
          scaleFrom={1.01}
          scaleTo={1.075}
          panXFrom={-10}
          panXTo={10}
          panYFrom={4}
          panYTo={-6}
          brightness={0.94}
          vignette={0.52}
        />
      </AbsoluteFill>

      {/* Dark scrim over right side so typography is effortless to read */}
      <AbsoluteFill
        style={{
          background:
            'linear-gradient(90deg, rgba(11,13,19,0.08) 0%, rgba(11,13,19,0.22) 40%, rgba(11,13,19,0.62) 72%, rgba(11,13,19,0.78) 100%)',
          pointerEvents: 'none',
        }}
      />

      {/* Sweeping volumetric golden lantern beam */}
      <svg
        width={1920}
        height={1080}
        viewBox="0 0 1920 1080"
        style={{
          position: 'absolute',
          inset: 0,
          pointerEvents: 'none',
          mixBlendMode: 'screen',
          opacity: beamProgress * 0.72 * beamPulse,
        }}
      >
        <defs>
          <linearGradient id="lantern-beam-grad" x1="0%" y1="50%" x2="100%" y2="50%">
            <stop offset="0%" stopColor={COLORS.cream} stopOpacity="0.62" />
            <stop offset="28%" stopColor={COLORS.amber} stopOpacity="0.34" />
            <stop offset="72%" stopColor={COLORS.honey} stopOpacity="0.12" />
            <stop offset="100%" stopColor={COLORS.honey} stopOpacity="0" />
          </linearGradient>
          <filter id="beam-blur">
            <feGaussianBlur stdDeviation="24" />
          </filter>
        </defs>
        <polygon
          points={`775,542 ${beamEndX},140 ${beamEndX},940 775,606`}
          fill="url(#lantern-beam-grad)"
          filter="url(#beam-blur)"
        />
      </svg>

      {/* Floating golden dust motes in the lantern beam */}
      <DustParticles
        count={44}
        xRange={[760, 1840]}
        yRange={[210, 840]}
        opacity={beamProgress * 0.85}
        seedOffset={1}
      />

      {/* Wordmark & subtitle resolved inside the warm beam */}
      <div
        style={{
          position: 'absolute',
          left: 930,
          top: 340,
          width: 860,
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'flex-start',
        }}
      >
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 24,
            opacity: logoOpacity,
            transform: `translateY(${logoY}px)`,
          }}
        >
          <LanternMark size={74} glowOpacity={0.95} />
          <div
            style={{
              fontFamily: FONTS.sans,
              fontSize: 96,
              fontWeight: 500,
              letterSpacing: `${logoTracking}em`,
              color: COLORS.text,
              lineHeight: 1,
              textShadow:
                '0 0 42px rgba(255, 194, 99, 0.34), 0 6px 28px rgba(0, 0, 0, 0.72)',
            }}
          >
            Lanterna
          </div>
        </div>

        <div
          style={{
            marginTop: 28,
            paddingLeft: 4,
            opacity: lineOpacity,
            transform: `translateY(${lineY}px)`,
            fontFamily: FONTS.sans,
            fontSize: 34,
            fontWeight: 400,
            letterSpacing: '-0.015em',
            lineHeight: 1.32,
            color: COLORS.cream,
            textShadow: '0 4px 24px rgba(0, 0, 0, 0.85)',
          }}
        >
          A video player that gets out of the way.
        </div>
      </div>
    </AbsoluteFill>
  );
};
