import React from 'react';
import { AbsoluteFill, Img, interpolate, staticFile, useCurrentFrame } from 'remotion';

interface FilmBackdropProps {
  src: string;
  durationInFrames: number;
  scaleFrom?: number;
  scaleTo?: number;
  panXFrom?: number;
  panXTo?: number;
  panYFrom?: number;
  panYTo?: number;
  brightness?: number;
  contrast?: number;
  saturate?: number;
  dimOverlay?: number;
  letterbox?: number; // px top & bottom subtle bar if > 0
  vignette?: number; // 0..1
  grainOpacity?: number;
  flickerStrength?: number;
}

export const FilmBackdrop: React.FC<FilmBackdropProps> = ({
  src,
  durationInFrames,
  scaleFrom = 1.02,
  scaleTo = 1.09,
  panXFrom = 0,
  panXTo = -18,
  panYFrom = 0,
  panYTo = -8,
  brightness = 1,
  contrast = 1.03,
  saturate = 1.04,
  dimOverlay = 0,
  letterbox = 0,
  vignette = 0.42,
  grainOpacity = 0.045,
  flickerStrength = 0.016,
}) => {
  const frame = useCurrentFrame();
  const progress = interpolate(frame, [0, Math.max(durationInFrames, 1)], [0, 1], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  const scale = interpolate(progress, [0, 1], [scaleFrom, scaleTo]);
  const panX = interpolate(progress, [0, 1], [panXFrom, panXTo]);
  const panY = interpolate(progress, [0, 1], [panYFrom, panYTo]);

  // Subtle organic cinema projector flicker
  const flicker =
    1 +
    flickerStrength *
      (0.55 * Math.sin(frame * 0.41) +
        0.3 * Math.sin(frame * 1.13 + 1.2) +
        0.15 * Math.cos(frame * 2.37));

  // Shift grain every 2 frames so it breathes like 24fps film
  const grainStep = Math.floor(frame / 2);
  const grainOffsetX = ((grainStep * 47) % 120) - 60;
  const grainOffsetY = ((grainStep * 73) % 120) - 60;

  return (
    <AbsoluteFill style={{ overflow: 'hidden', backgroundColor: '#0B0D13' }}>
      <AbsoluteFill
        style={{
          transform: `translate3d(${panX}px, ${panY}px, 0) scale(${scale})`,
          transformOrigin: 'center center',
          filter: `brightness(${(brightness * flicker).toFixed(4)}) contrast(${contrast}) saturate(${saturate})`,
        }}
      >
        <Img
          src={staticFile(src)}
          style={{
            width: '100%',
            height: '100%',
            objectFit: 'cover',
          }}
        />
      </AbsoluteFill>

      {/* Soft cinematic vignette */}
      {vignette > 0 && (
        <AbsoluteFill
          style={{
            background: `radial-gradient(ellipse 84% 78% at 50% 48%, rgba(0,0,0,0) 42%, rgba(7,9,13,${vignette}) 100%)`,
            pointerEvents: 'none',
          }}
        />
      )}

      {/* Optional subtle top readability wash */}
      <AbsoluteFill
        style={{
          background:
            'linear-gradient(180deg, rgba(8,10,15,0.42) 0%, rgba(8,10,15,0.0) 24%, rgba(8,10,15,0.0) 76%, rgba(8,10,15,0.36) 100%)',
          pointerEvents: 'none',
        }}
      />

      {/* Optional dim overlay */}
      {dimOverlay > 0 && (
        <AbsoluteFill
          style={{
            backgroundColor: `rgba(11, 13, 19, ${dimOverlay})`,
            pointerEvents: 'none',
          }}
        />
      )}

      {/* Subtle animated film grain */}
      {grainOpacity > 0 && (
        <AbsoluteFill
          style={{
            opacity: grainOpacity,
            mixBlendMode: 'overlay',
            pointerEvents: 'none',
            overflow: 'hidden',
          }}
        >
          <svg
            width="2100"
            height="1260"
            style={{
              position: 'absolute',
              left: grainOffsetX - 90,
              top: grainOffsetY - 90,
            }}
          >
            <filter id="lanterna-film-grain">
              <feTurbulence
                type="fractalNoise"
                baseFrequency="0.72"
                numOctaves="2"
                seed={(grainStep % 19) + 1}
                stitchTiles="stitch"
              />
              <feColorMatrix type="saturate" values="0" />
            </filter>
            <rect width="100%" height="100%" filter="url(#lanterna-film-grain)" />
          </svg>
        </AbsoluteFill>
      )}

      {/* Optional cinematic letterbox */}
      {letterbox > 0 && (
        <>
          <div
            style={{
              position: 'absolute',
              top: 0,
              left: 0,
              right: 0,
              height: letterbox,
              backgroundColor: '#050609',
            }}
          />
          <div
            style={{
              position: 'absolute',
              bottom: 0,
              left: 0,
              right: 0,
              height: letterbox,
              backgroundColor: '#050609',
            }}
          />
        </>
      )}
    </AbsoluteFill>
  );
};
