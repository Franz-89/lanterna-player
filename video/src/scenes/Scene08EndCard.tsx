import React from 'react';
import { AbsoluteFill, Easing, interpolate, useCurrentFrame } from 'remotion';
import { DustParticles, LanternMark } from '../components/LanternaUI';
import { COLORS, FONTS } from '../theme';

export const Scene08EndCard: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useCurrentFrame();

  const sceneIn = interpolate(frame, [0, 14], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  // Gentle fade to pure black at the very end with the resolving music
  const fadeToBlack = interpolate(frame, [durationInFrames - 44, durationInFrames - 6], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.inOut(Easing.quad),
  });

  const markReveal = interpolate(frame, [6, 30], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  const titleReveal = interpolate(frame, [16, 40], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  const subReveal = interpolate(frame, [30, 54], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  const urlReveal = interpolate(frame, [42, 66], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });

  const glowBreathe = 0.86 + 0.14 * Math.sin(frame * 0.08);

  return (
    <AbsoluteFill
      style={{
        backgroundColor: COLORS.ink,
        opacity: sceneIn,
        alignItems: 'center',
        justifyContent: 'center',
      }}
    >
      {/* Warm ambient lantern halo behind centerpiece */}
      <div
        style={{
          position: 'absolute',
          left: '50%',
          top: '44%',
          width: 980,
          height: 980,
          transform: `translate(-50%, -50%) scale(${0.96 + glowBreathe * 0.06})`,
          borderRadius: '50%',
          background:
            'radial-gradient(circle, rgba(255,194,99,0.22) 0%, rgba(255,135,32,0.11) 28%, rgba(250,151,48,0.03) 52%, rgba(11,13,19,0) 74%)',
          opacity: markReveal * glowBreathe,
          pointerEvents: 'none',
        }}
      />

      {/* Subtle floating warm dust motes */}
      <DustParticles
        count={28}
        xRange={[340, 1580]}
        yRange={[160, 820]}
        opacity={markReveal * 0.55}
        seedOffset={8}
      />

      {/* Center lockup (slightly above dead center for generous bottom safe margin) */}
      <div
        style={{
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'center',
          paddingBottom: 70,
          zIndex: 10,
        }}
      >
        <div
          style={{
            opacity: markReveal,
            transform: `translateY(${(1 - markReveal) * 14}px) scale(${0.92 + markReveal * 0.08})`,
          }}
        >
          <LanternMark size={112} glowOpacity={glowBreathe} />
        </div>

        <div
          style={{
            marginTop: 26,
            opacity: titleReveal,
            transform: `translateY(${(1 - titleReveal) * 14}px)`,
            fontFamily: FONTS.sans,
            fontSize: 92,
            fontWeight: 500,
            letterSpacing: '-0.025em',
            lineHeight: 1.05,
            color: COLORS.text,
            textShadow: '0 0 46px rgba(255, 194, 99, 0.34), 0 6px 26px rgba(0, 0, 0, 0.6)',
          }}
        >
          Lanterna
        </div>

        <div
          style={{
            marginTop: 22,
            opacity: subReveal,
            transform: `translateY(${(1 - subReveal) * 10}px)`,
            fontFamily: FONTS.sans,
            fontSize: 30,
            fontWeight: 400,
            letterSpacing: '-0.01em',
            color: 'rgba(255, 255, 255, 0.84)',
          }}
        >
          Free for Windows 10 and 11
        </div>

        <div
          style={{
            marginTop: 32,
            opacity: urlReveal,
            transform: `translateY(${(1 - urlReveal) * 10}px)`,
            fontFamily: FONTS.mono,
            fontSize: 22,
            fontWeight: 500,
            letterSpacing: '0.01em',
            color: COLORS.amber,
            padding: '10px 24px',
            borderRadius: 999,
            backgroundColor: 'rgba(255, 194, 99, 0.08)',
            border: '1px solid rgba(255, 194, 99, 0.28)',
          }}
        >
          franz-89.github.io/lanterna-player
        </div>
      </div>

      {/* Final fade to black */}
      {fadeToBlack > 0.001 && (
        <AbsoluteFill
          style={{
            backgroundColor: '#000000',
            opacity: fadeToBlack,
            zIndex: 50,
          }}
        />
      )}
    </AbsoluteFill>
  );
};
