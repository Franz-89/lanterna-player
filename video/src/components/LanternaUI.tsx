import React from 'react';
import { interpolate, useCurrentFrame } from 'remotion';
import { COLORS, FONTS, glassPanelStyle } from '../theme';

/**
 * Faithful SVG recreation of Lanterna's lantern mark (from states/empty.png)
 */
export const LanternMark: React.FC<{
  size?: number;
  glowOpacity?: number;
}> = ({ size = 96, glowOpacity = 0.9 }) => {
  return (
    <div
      style={{
        position: 'relative',
        width: size,
        height: size,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
      }}
    >
      {/* Warm ambient glow */}
      <div
        style={{
          position: 'absolute',
          width: size * 2.8,
          height: size * 2.8,
          borderRadius: '50%',
          background:
            'radial-gradient(circle, rgba(255,194,99,0.42) 0%, rgba(255,135,32,0.22) 32%, rgba(250,151,48,0.06) 58%, rgba(11,13,19,0) 76%)',
          opacity: glowOpacity,
          pointerEvents: 'none',
        }}
      />
      <svg
        width={size}
        height={size}
        viewBox="0 0 120 120"
        fill="none"
        style={{ position: 'relative', filter: 'drop-shadow(0 0 16px rgba(255, 194, 99, 0.38))' }}
      >
        {/* Top bail ring */}
        <path
          d="M46 28 C46 15, 74 15, 74 28"
          stroke={COLORS.amber}
          strokeWidth="4.2"
          strokeLinecap="round"
        />
        {/* Cap */}
        <rect x="33" y="27" width="54" height="9.5" rx="4.75" fill={COLORS.amber} />
        {/* Cage body outline */}
        <rect
          x="39"
          y="36.5"
          width="42"
          height="54"
          rx="8"
          fill="rgba(255, 194, 99, 0.14)"
          stroke={COLORS.amber}
          strokeWidth="4.5"
        />
        {/* Glowing inner flame capsule */}
        <rect x="54.5" y="49" width="11" height="29" rx="5.5" fill={COLORS.cream} />
        {/* Base */}
        <rect x="33" y="90.5" width="54" height="10" rx="5" fill={COLORS.amber} />
      </svg>
    </div>
  );
};

/**
 * Faithful recreation of Lanterna's top-center OSD pill (from 3b/12-speed-osd.png)
 */
export const OsdPill: React.FC<{
  text: string;
  opacity: number;
  translateY?: number;
  icon?: React.ReactNode;
}> = ({ text, opacity, translateY = 0, icon }) => {
  if (opacity <= 0.005) return null;
  return (
    <div
      style={{
        position: 'absolute',
        top: 30,
        left: '50%',
        transform: `translate(-50%, ${translateY}px)`,
        opacity,
        ...glassPanelStyle(0.76, 999),
        height: 52,
        padding: '0 28px',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        gap: 10,
        zIndex: 40,
        whiteSpace: 'nowrap',
      }}
    >
      {icon}
      <span
        style={{
          fontFamily: FONTS.sans,
          fontSize: 21,
          fontWeight: 600,
          letterSpacing: '-0.01em',
          color: COLORS.text,
        }}
      >
        {text}
      </span>
    </div>
  );
};

/**
 * Editorial on-screen copy: short, plain, confident, crisp legibility over film.
 */
export const SceneHeadline: React.FC<{
  text: string;
  subtext?: string;
  opacity: number;
  translateY?: number;
  position?: 'top-left' | 'top-center' | 'bottom-left';
}> = ({ text, subtext, opacity, translateY = 0, position = 'top-left' }) => {
  if (opacity <= 0.005) return null;

  const posStyle: React.CSSProperties =
    position === 'top-center'
      ? { top: 96, left: '50%', transform: `translate(-50%, ${translateY}px)`, textAlign: 'center' }
      : position === 'bottom-left'
        ? { bottom: 132, left: 72, transform: `translateY(${translateY}px)`, textAlign: 'left' }
        : { top: 68, left: 72, transform: `translateY(${translateY}px)`, textAlign: 'left' };

  return (
    <div
      style={{
        position: 'absolute',
        ...posStyle,
        opacity,
        zIndex: 30,
        maxWidth: 960,
        pointerEvents: 'none',
      }}
    >
      <div
        style={{
          fontFamily: FONTS.sans,
          fontSize: 44,
          fontWeight: 600,
          letterSpacing: '-0.025em',
          lineHeight: 1.12,
          color: COLORS.text,
          textShadow: '0 4px 28px rgba(0,0,0,0.72), 0 1px 4px rgba(0,0,0,0.8)',
        }}
      >
        {text}
      </div>
      {subtext && (
        <div
          style={{
            marginTop: 10,
            fontFamily: FONTS.sans,
            fontSize: 23,
            fontWeight: 400,
            letterSpacing: '-0.01em',
            color: COLORS.textDim,
            textShadow: '0 2px 18px rgba(0,0,0,0.75)',
          }}
        >
          {subtext}
        </div>
      )}
    </div>
  );
};

/**
 * Deterministic floating dust particles in warm lantern light.
 */
export const DustParticles: React.FC<{
  count?: number;
  xRange?: [number, number];
  yRange?: [number, number];
  opacity?: number;
  seedOffset?: number;
}> = ({
  count = 36,
  xRange = [560, 1780],
  yRange = [180, 860],
  opacity = 0.8,
  seedOffset = 0,
}) => {
  const frame = useCurrentFrame();
  const particles = Array.from({ length: count }, (_, i) => {
    const s = i + 1 + seedOffset * 100;
    const rx = ((Math.sin(s * 12.9898) * 43758.5453) % 1 + 1) % 1;
    const ry = ((Math.sin(s * 78.233) * 19341.1234) % 1 + 1) % 1;
    const rSize = ((Math.sin(s * 39.425) * 9182.34) % 1 + 1) % 1;
    const speedX = 0.25 + rx * 0.65;
    const speedY = -0.18 - ry * 0.32;

    const baseX = xRange[0] + rx * (xRange[1] - xRange[0]);
    const baseY = yRange[0] + ry * (yRange[1] - yRange[0]);

    const x = baseX + frame * speedX + Math.sin(frame * 0.04 + s) * 8;
    const y = baseY + frame * speedY + Math.cos(frame * 0.035 + s * 1.7) * 6;
    const radius = 1.4 + rSize * 2.8;
    const twinkle = interpolate(Math.sin(frame * 0.08 + s * 2.3), [-1, 1], [0.22, 0.92]);

    return { x, y, radius, twinkle, warm: i % 3 === 0 };
  });

  return (
    <svg
      width={1920}
      height={1080}
      viewBox="0 0 1920 1080"
      style={{ position: 'absolute', inset: 0, pointerEvents: 'none', opacity }}
    >
      {particles.map((p, idx) => (
        <circle
          key={idx}
          cx={p.x}
          cy={p.y}
          r={p.radius}
          fill={p.warm ? COLORS.amber : COLORS.cream}
          opacity={p.twinkle}
        />
      ))}
    </svg>
  );
};
