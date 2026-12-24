import React from 'react';
import { interpolate, useCurrentFrame } from 'remotion';
import { COLORS, FONTS, glassPanelStyle } from '../theme';

/**
 * The Lanterna icon (shared/brand/app.svg): the lantern on a dark rounded tile, or the bare
 * lantern with its glow when `tile` is false.
 */
export const LanternMark: React.FC<{
  size?: number;
  tile?: boolean;
}> = ({ size = 96, tile = true }) => {
  const id = tile ? 'lm-t' : 'lm-b';
  return (
    <svg width={size} height={size} viewBox="0 0 256 256" fill="none" style={{ display: 'block', overflow: 'visible' }}>
      <defs>
        <radialGradient id={`${id}-g1`} cx="0" cy="111" r="110" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="rgb(255,135,31)" stopOpacity="0.24" />
          <stop offset="1" stopColor="rgb(255,135,31)" stopOpacity="0" />
        </radialGradient>
        <radialGradient id={`${id}-g2`} cx="0" cy="99" r="50" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="rgb(255,194,99)" stopOpacity="0.26" />
          <stop offset="1" stopColor="rgb(255,194,99)" stopOpacity="0" />
        </radialGradient>
        <radialGradient id={`${id}-g3`} cx="0" cy="101" r="31" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="rgb(255,194,99)" stopOpacity="0.85" />
          <stop offset="1" stopColor="rgb(255,194,99)" stopOpacity="0" />
        </radialGradient>
        <linearGradient id={`${id}-lens`} x1="0" y1="73" x2="0" y2="126" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="rgb(250,150,48)" stopOpacity="0.5" />
          <stop offset="0.24" stopColor="rgb(255,194,99)" stopOpacity="0.15" />
          <stop offset="0.68" stopColor="rgb(255,194,99)" stopOpacity="0.4" />
          <stop offset="1" stopColor="rgb(250,150,48)" stopOpacity="0.8" />
        </linearGradient>
        <linearGradient id={`${id}-cap`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="rgb(255,235,189)" />
          <stop offset="0.24" stopColor="rgb(255,194,99)" />
          <stop offset="0.68" stopColor="rgb(255,194,99)" />
          <stop offset="1" stopColor="rgb(250,150,48)" />
        </linearGradient>
        <linearGradient id={`${id}-rim`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#fff" stopOpacity="0.61" />
          <stop offset="0.24" stopColor="#fff" stopOpacity="0.26" />
          <stop offset="0.68" stopColor="#fff" stopOpacity="0.11" />
          <stop offset="1" stopColor="#fff" stopOpacity="0.3" />
        </linearGradient>
        <linearGradient id={`${id}-tile`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#2b2622" />
          <stop offset="1" stopColor="#15120f" />
        </linearGradient>
        <clipPath id={`${id}-clip`}>
          <rect x="8" y="8" width="240" height="240" rx="52" />
        </clipPath>
      </defs>
      {tile && <rect x="8" y="8" width="240" height="240" rx="52" fill={`url(#${id}-tile)`} />}
      <g clipPath={tile ? `url(#${id}-clip)` : undefined}>
        <g transform="translate(128,128) scale(2.25) translate(0,-89.5)">
          <circle cx="0" cy="111" r="110" fill={`url(#${id}-g1)`} />
          <circle cx="0" cy="99" r="50" fill={`url(#${id}-g2)`} />
          <rect x="-11" y="49" width="22" height="26" rx="11" fill="none" stroke="rgb(255,194,99)" strokeWidth="2.6" />
          <rect x="-21" y="73" width="42" height="53" rx="10" fill={`url(#${id}-lens)`} />
          <rect x="-21" y="73" width="42" height="53" rx="10" fill="none" stroke="rgb(255,194,99)" strokeWidth="2" />
          <rect x="-16" y="82" width="2" height="23" rx="1" fill="rgb(255,235,189)" fillOpacity="0.6" />
          <circle cx="0" cy="101" r="31" fill={`url(#${id}-g3)`} />
          <rect x="-5.5" y="87" width="11" height="25" rx="5.5" fill="rgb(255,235,189)" />
          <rect x="-2.5" y="92" width="5" height="18" rx="2.5" fill="#fff" fillOpacity="0.98" />
          <rect x="-25" y="67" width="50" height="9" rx="4.5" fill={`url(#${id}-cap)`} />
          <rect x="-24.6" y="67.4" width="49.2" height="8.2" rx="4.1" fill="none" stroke={`url(#${id}-rim)`} strokeWidth="0.8" />
          <rect x="-25" y="121" width="50" height="9" rx="4.5" fill={`url(#${id}-cap)`} />
          <rect x="-24.6" y="121.4" width="49.2" height="8.2" rx="4.1" fill="none" stroke={`url(#${id}-rim)`} strokeWidth="0.8" />
        </g>
      </g>
    </svg>
  );
};

/** Mouse pointer; `press` 0..1 squeezes it for a click. */
export const Cursor: React.FC<{ x: number; y: number; press?: number; opacity?: number }> = ({
  x,
  y,
  press = 0,
  opacity = 1,
}) => (
  <svg
    width="46"
    height="46"
    viewBox="0 0 28 28"
    style={{
      position: 'absolute',
      left: x - 6,
      top: y - 3,
      opacity,
      zIndex: 90,
      transform: `scale(${1 - 0.14 * press})`,
      transformOrigin: '6px 3px',
      filter: 'drop-shadow(0 4px 10px rgba(0,0,0,0.6))',
      pointerEvents: 'none',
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
);

/** Expanding ring under a click. `t` is 0..1 over the ring's life. */
export const ClickRing: React.FC<{ x: number; y: number; t: number }> = ({ x, y, t }) =>
  t <= 0 || t >= 1 ? null : (
    <div
      style={{
        position: 'absolute',
        left: x - 36,
        top: y - 36,
        width: 72,
        height: 72,
        borderRadius: '50%',
        border: `3px solid ${COLORS.amberFocus}`,
        transform: `scale(${0.35 + t * 1.2})`,
        opacity: 1 - t,
        zIndex: 89,
        pointerEvents: 'none',
      }}
    />
  );

/**
 * Faithful recreation of Lanterna's top-center OSD pill (from 3b/12-speed-osd.png)
 */
export const OsdPill: React.FC<{
  text: string;
  opacity: number;
  translateY?: number;
  icon?: React.ReactNode;
  centerX?: number;
}> = ({ text, opacity, translateY = 0, icon, centerX = 960 }) => {
  if (opacity <= 0.005) return null;
  return (
    <div
      style={{
        position: 'absolute',
        top: 44,
        left: centerX,
        transform: `translate(-50%, ${translateY}px)`,
        opacity,
        ...glassPanelStyle(0.76, 999),
        height: 68,
        padding: '0 40px',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        gap: 14,
        zIndex: 40,
        whiteSpace: 'nowrap',
      }}
    >
      {icon}
      <span
        style={{
          fontFamily: FONTS.sans,
          fontSize: 30,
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
      ? { top: 110, left: '50%', transform: `translate(-50%, ${translateY}px)`, textAlign: 'center' }
      : position === 'bottom-left'
        ? { bottom: 150, left: 96, transform: `translateY(${translateY}px)`, textAlign: 'left' }
          : { top: 84, left: 96, transform: `translateY(${translateY}px)`, textAlign: 'left' };

  return (
    <div
      style={{
        position: 'absolute',
        ...posStyle,
        opacity,
        zIndex: 30,
        maxWidth: 1240,
        pointerEvents: 'none',
      }}
    >
      <div
        style={{
          position: 'absolute',
          left: -140,
          top: -110,
          width: 1560,
          height: 400,
          background:
            'radial-gradient(ellipse 62% 56% at 32% 38%, rgba(5,7,11,0.62) 0%, rgba(5,7,11,0.3) 55%, rgba(5,7,11,0) 100%)',
          zIndex: -1,
        }}
      />
      <div
        style={{
          fontFamily: FONTS.sans,
          fontSize: 66,
          fontWeight: 600,
          letterSpacing: '-0.022em',
          lineHeight: 1.1,
          whiteSpace: 'pre-line',
          color: COLORS.text,
          textShadow: '0 4px 28px rgba(0,0,0,0.72), 0 1px 4px rgba(0,0,0,0.8)',
        }}
      >
        {text}
      </div>
      {subtext && (
        <div
          style={{
            marginTop: 14,
            fontFamily: FONTS.sans,
            fontSize: 32,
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
