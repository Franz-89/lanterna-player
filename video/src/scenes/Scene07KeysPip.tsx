import React from 'react';
import { AbsoluteFill, Easing, interpolate, useCurrentFrame } from 'remotion';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { OsdPill, SceneHeadline } from '../components/LanternaUI';
import { COLORS, FONTS, glassPanelStyle, SAFE_BOTTOM } from '../theme';

const KEYS = [
  { key: 'Space', label: 'Space', osd: 'Paused', start: 8, end: 22, width: 156 },
  { key: 'F', label: 'F', osd: 'Fullscreen', start: 23, end: 37, width: 88 },
  { key: 'Left', label: '←', osd: '−5 s', start: 38, end: 52, width: 88 },
  { key: 'Right', label: '→', osd: '+5 s', start: 53, end: 67, width: 88 },
  { key: 'M', label: 'M', osd: 'Muted', start: 68, end: 82, width: 88 },
];

const PIP_ENTER_START = 88;
const PIP_ENTER_END = 110;
const PIP_EXIT_START = 144;
const PIP_EXIT_END = 166;

export const Scene07KeysPip: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useCurrentFrame();

  const sceneIn = interpolate(frame, [0, 8], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });
  const sceneOut = interpolate(frame, [durationInFrames - 10, durationInFrames], [1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // Active keycap & OSD during Part A (frames 0..86)
  const activeKey = KEYS.find((k) => frame >= k.start && frame <= k.end);
  const keyOsdOpacity = activeKey
    ? interpolate(
        frame,
        [activeKey.start, activeKey.start + 3, activeKey.end - 3, activeKey.end],
        [0, 1, 1, 0],
        { extrapolateLeft: 'clamp', extrapolateRight: 'clamp' },
      )
    : 0;

  // Brief center pause glyph pulse on Space press (faithful to facts.md!)
  const pauseGlyphProgress = interpolate(frame, [9, 13, 21], [0, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // Keycaps row fades in cleanly and exits before PiP shrinks
  const keysRowOpacity = interpolate(frame, [4, 14, 80, 88], [0, 1, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // Part B: PiP shrink and return interpolation (0 = full 1920x1080, 1 = PiP mini window)
  const pipEnter = interpolate(frame, [PIP_ENTER_START, PIP_ENTER_END], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.out(Easing.cubic),
  });
  const pipReturn = interpolate(frame, [PIP_EXIT_START, PIP_EXIT_END], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
    easing: Easing.inOut(Easing.cubic),
  });
  const pipAmount = pipEnter * (1 - pipReturn);

  // Target PiP mini window geometry (bottom-right, safely above bottom 90px band!)
  const pipW = interpolate(pipAmount, [0, 1], [1920, 544]);
  const pipH = interpolate(pipAmount, [0, 1], [1080, 306]);
  const pipLeft = interpolate(pipAmount, [0, 1], [0, 1920 - 544 - 64]);
  const pipTop = interpolate(pipAmount, [0, 1], [0, 1080 - 306 - SAFE_BOTTOM - 22]);
  const pipRadius = interpolate(pipAmount, [0, 1], [0, 18]);

  const pipOsdOpacity = interpolate(frame, [88, 96, 122, 132], [0, 1, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  // Headline split cleanly across Part A and Part B
  const headAOpacity = interpolate(frame, [4, 16, 82, 90], [0, 1, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });
  const headBOpacity = interpolate(frame, [92, 106, 152, 164], [0, 1, 1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn * sceneOut }}>
      {/* Dim minimal desktop-like backdrop revealed when video shrinks into PiP */}
      {pipAmount > 0.01 && (
        <AbsoluteFill
          style={{
            background:
              'radial-gradient(ellipse 90% 80% at 24% 30%, #171C28 0%, #0E1118 55%, #090B10 100%)',
            opacity: pipAmount,
          }}
        >
          {/* Minimal dim workspace window silhouette on the left so PiP context is immediate */}
          <div
            style={{
              position: 'absolute',
              left: 72,
              top: 190,
              width: 1120,
              height: 670,
              borderRadius: 20,
              backgroundColor: 'rgba(18, 22, 32, 0.72)',
              border: '1px solid rgba(255,255,255,0.07)',
              boxShadow: '0 24px 64px rgba(0,0,0,0.55)',
              padding: '28px 34px',
              display: 'flex',
              flexDirection: 'column',
              gap: 22,
            }}
          >
            {/* Subtle Windows-style window header bar */}
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
              <div
                style={{
                  width: 190,
                  height: 12,
                  borderRadius: 6,
                  backgroundColor: 'rgba(255,255,255,0.09)',
                }}
              />
              <div style={{ display: 'flex', alignItems: 'center', gap: 18, opacity: 0.25 }}>
                <div style={{ width: 12, height: 1.5, backgroundColor: '#FFFFFF' }} />
                <div style={{ width: 11, height: 11, border: '1.5px solid #FFFFFF', borderRadius: 2 }} />
                <svg width="11" height="11" viewBox="0 0 12 12" fill="none">
                  <path d="M2 2L10 10M10 2L2 10" stroke="#FFFFFF" strokeWidth="1.5" strokeLinecap="round" />
                </svg>
              </div>
            </div>

            {/* Abstract calm document/editor skeleton lines */}
            <div style={{ display: 'flex', flexDirection: 'column', gap: 16, marginTop: 12 }}>
              {[0.52, 0.78, 0.68, 0.44, 0.84, 0.72, 0.61, 0.36, 0.76, 0.58].map((w, idx) => (
                <div
                  key={idx}
                  style={{
                    width: `${w * 100}%`,
                    height: 14,
                    borderRadius: 7,
                    backgroundColor:
                      idx === 0 || idx === 4
                        ? 'rgba(255, 255, 255, 0.11)'
                        : 'rgba(255, 255, 255, 0.055)',
                  }}
                />
              ))}
            </div>
          </div>
        </AbsoluteFill>
      )}

      {/* Video container: full frame during Part A, smoothly shrinks into PiP mini window during Part B */}
      <div
        style={{
          position: 'absolute',
          left: pipLeft,
          top: pipTop,
          width: pipW,
          height: pipH,
          borderRadius: pipRadius,
          overflow: 'hidden',
          boxShadow:
            pipAmount > 0.05
              ? `0 28px 72px rgba(0, 0, 0, ${0.78 * pipAmount}), 0 0 0 1px rgba(255, 255, 255, ${0.22 * pipAmount})`
              : 'none',
          zIndex: 20,
        }}
      >
        <FilmBackdrop
          src="stills/02-train.jpg"
          durationInFrames={durationInFrames}
          scaleFrom={1.03}
          scaleTo={1.11}
          panXFrom={-16}
          panXTo={22}
          panYFrom={-4}
          panYTo={6}
          vignette={0.36}
        />

        {/* Faithful Lanterna PiP floating glass mini-bar (from 3b/20-pip.png) */}
        {pipAmount > 0.4 && (
          <div
            style={{
              position: 'absolute',
              bottom: 16,
              left: '50%',
              transform: 'translateX(-50%)',
              opacity: interpolate(pipAmount, [0.45, 0.9], [0, 1], {
                extrapolateLeft: 'clamp',
                extrapolateRight: 'clamp',
              }),
              ...glassPanelStyle(0.76, 999),
              width: 248,
              height: 52,
              padding: '0 22px',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
            }}
          >
            {/* Restore icon */}
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none">
              <path
                d="M15 3H21V9M9 21H3V15M21 3L14 10M3 21L10 14"
                stroke="#FFFFFF"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>

            {/* Center circular play/pause button */}
            <div
              style={{
                width: 38,
                height: 38,
                borderRadius: '50%',
                backgroundColor: 'rgba(255,255,255,0.16)',
                border: '1px solid rgba(255,255,255,0.28)',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
              }}
            >
              <svg width="16" height="16" viewBox="0 0 18 18" fill="none">
                <rect x="4" y="3" width="3.2" height="12" rx="1" fill="#FFFFFF" />
                <rect x="10.8" y="3" width="3.2" height="12" rx="1" fill="#FFFFFF" />
              </svg>
            </div>

            {/* Close X icon */}
            <svg width="19" height="19" viewBox="0 0 24 24" fill="none">
              <path
                d="M6 6L18 18M18 6L6 18"
                stroke="#FFFFFF"
                strokeWidth="2"
                strokeLinecap="round"
              />
            </svg>
          </div>
        )}
      </div>

      {/* Center pause glyph pulse on Space press */}
      {pauseGlyphProgress > 0.02 && (
        <div
          style={{
            position: 'absolute',
            left: '50%',
            top: '46%',
            transform: `translate(-50%, -50%) scale(${0.86 + pauseGlyphProgress * 0.18})`,
            opacity: pauseGlyphProgress * 0.9,
            width: 96,
            height: 96,
            borderRadius: '50%',
            ...glassPanelStyle(0.72, 999),
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            zIndex: 35,
          }}
        >
          <svg width="34" height="34" viewBox="0 0 28 28" fill="none">
            <rect x="6.5" y="5" width="5" height="18" rx="1.5" fill="#FFFFFF" />
            <rect x="16.5" y="5" width="5" height="18" rx="1.5" fill="#FFFFFF" />
          </svg>
        </div>
      )}

      {/* Top-center OSD pill for keycaps OR Picture-in-Picture */}
      {activeKey && <OsdPill text={activeKey.osd} opacity={keyOsdOpacity} />}
      {!activeKey && pipOsdOpacity > 0.01 && (
        <OsdPill text="Picture-in-Picture" opacity={pipOsdOpacity} />
      )}

      {/* Headlines */}
      <SceneHeadline text="Keyboard first." opacity={headAOpacity} position="top-left" />
      <SceneHeadline
        text="Picture-in-picture when you need it."
        opacity={headBOpacity}
        translateY={(1 - headBOpacity) * 10}
        position="top-left"
      />

      {/* Row of tactile glass keycaps: Space, F, ←, →, M */}
      {keysRowOpacity > 0.01 && (
        <div
          style={{
            position: 'absolute',
            left: '50%',
            bottom: SAFE_BOTTOM + 52,
            transform: 'translateX(-50%)',
            opacity: keysRowOpacity,
            display: 'flex',
            alignItems: 'center',
            gap: 18,
            zIndex: 35,
          }}
        >
          {KEYS.map((k) => {
            const isLit = frame >= k.start && frame <= k.end;
            const press = isLit
              ? interpolate(frame, [k.start, k.start + 3, k.end - 3, k.end], [0, 1, 1, 0], {
                  extrapolateLeft: 'clamp',
                  extrapolateRight: 'clamp',
                })
              : 0;

            return (
              <div
                key={k.key}
                style={{
                  ...glassPanelStyle(isLit ? 0.86 : 0.72, 16),
                  width: k.width,
                  height: 82,
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  transform: `translateY(${press * 4}px) scale(${1 - press * 0.04})`,
                  borderColor: isLit
                    ? COLORS.amberFocus
                    : 'rgba(255, 255, 255, 0.2)',
                  boxShadow: isLit
                    ? `0 0 0 2px rgba(255, 212, 133, 0.45), 0 0 32px rgba(255, 194, 99, 0.36), 0 10px 28px rgba(0,0,0,0.6)`
                    : '0 14px 34px rgba(0,0,0,0.52), inset 0 1px 0 rgba(255,255,255,0.34)',
                  backgroundColor: isLit
                    ? 'rgba(255, 194, 99, 0.22)'
                    : 'rgba(12, 14, 20, 0.74)',
                }}
              >
                <span
                  style={{
                    fontFamily: k.key === 'Space' ? FONTS.sans : FONTS.mono,
                    fontSize: k.key === 'Space' ? 22 : 28,
                    fontWeight: 600,
                    color: isLit ? COLORS.cream : COLORS.text,
                    letterSpacing: k.key === 'Space' ? '0.02em' : '0',
                  }}
                >
                  {k.label}
                </span>
              </div>
            );
          })}
        </div>
      )}
    </AbsoluteFill>
  );
};
