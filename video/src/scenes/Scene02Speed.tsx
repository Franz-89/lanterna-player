import React from 'react';
import { AbsoluteFill, interpolate, useCurrentFrame } from 'remotion';
import { ramp } from '../anim';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { ClickRing, Cursor, LanternMark, SceneHeadline } from '../components/LanternaUI';
import { speed } from '../data';
import { COLORS, FONTS, glassPanelStyle } from '../theme';

const CUT = 30; // the hard cut to the playing video
const CARD_IN = 52;

const BAR_MAX = 880; // px of the longest bar

/** Race of one benchmark row: Lanterna reaches its first frame sooner than VLC. */
const BenchRow: React.FC<{ index: number; start: number; frame: number }> = ({ index, start, frame }) => {
  const row = speed.rows[index];
  const maxMs = Math.max(...speed.rows.flatMap((r) => [r.lanternaMs, r.vlcMs]));
  const msPerFrame = 25; // purely visual pace
  const t = Math.max(0, frame - start) * msPerFrame;
  const lt = Math.min(1, t / row.lanternaMs);
  const vlc = Math.min(1, t / row.vlcMs);
  const lanternaDone = t >= row.lanternaMs;
  const vlcDone = t >= row.vlcMs;
  const pct = ramp(frame, start + row.lanternaMs / msPerFrame, start + row.lanternaMs / msPerFrame + 8);
  const show = ramp(frame, start - 6, start + 4);

  const bar = (label: string, frac: number, ms: number, hot: boolean, done: boolean) => (
    <div style={{ display: 'flex', alignItems: 'center', gap: 22, height: 52 }}>
      <div
        style={{
          width: 150,
          fontFamily: FONTS.sans,
          fontSize: 30,
          fontWeight: hot ? 600 : 500,
          color: hot ? COLORS.text : COLORS.textDim,
        }}
      >
        {label}
      </div>
      <div style={{ width: BAR_MAX, height: 18, borderRadius: 9, background: 'rgba(255,255,255,0.08)', overflow: 'hidden' }}>
        <div
          style={{
            width: `${frac * (ms / maxMs) * 100}%`,
            height: '100%',
            borderRadius: 9,
            background: hot
              ? `linear-gradient(90deg, ${COLORS.honey}, ${COLORS.amber})`
              : 'linear-gradient(90deg, rgba(160,168,186,0.55), rgba(190,198,214,0.7))',
            boxShadow: hot && done ? '0 0 22px rgba(255,194,99,0.5)' : undefined,
          }}
        />
      </div>
    </div>
  );

  return (
    <div style={{ opacity: show, transform: `translateY(${(1 - show) * 16}px)` }}>
      <div style={{ display: 'flex', alignItems: 'baseline', justifyContent: 'space-between', marginBottom: 10 }}>
        <div style={{ fontFamily: FONTS.mono, fontSize: 28, fontWeight: 500, color: COLORS.amber, letterSpacing: '0.02em' }}>
          {row.label}
        </div>
        <div style={{ display: 'flex', alignItems: 'baseline', gap: 16, opacity: pct, transform: `translateY(${(1 - pct) * 10}px)` }}>
          <span style={{ fontFamily: FONTS.sans, fontSize: 84, fontWeight: 600, letterSpacing: '-0.03em', color: COLORS.amber, lineHeight: 1 }}>
            {row.percentText}
          </span>
          <span style={{ fontFamily: FONTS.sans, fontSize: 28, color: COLORS.textDim }}>{speed.headline}</span>
        </div>
      </div>
      {bar('Lanterna', lt, row.lanternaMs, true, lanternaDone)}
      {bar('VLC', vlc, row.vlcMs, false, vlcDone)}
    </div>
  );
};

export const Scene02Speed: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useCurrentFrame();
  const sceneIn = ramp(frame, 0, 8);

  const move = ramp(frame, 2, 14);
  const cx = interpolate(move, [0, 1], [1260, 1000]);
  const cy = interpolate(move, [0, 1], [760, 598]);
  const click1 = ramp(frame, 15, 17) * (1 - ramp(frame, 19, 23));
  const click2 = ramp(frame, 22, 24) * (1 - ramp(frame, 26, 29));
  const press = Math.max(click1, click2);

  const playing = frame >= CUT;
  const card = ramp(frame, CARD_IN, CARD_IN + 18);
  const dim = interpolate(card, [0, 1], [0.04, 0.6]);

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn }}>
      {!playing ? (
        <AbsoluteFill
          style={{
            background: 'radial-gradient(ellipse 75% 65% at 50% 52%, rgba(30,35,50,0.8) 0%, rgba(11,13,19,1) 74%)',
          }}
        >
          <div
            style={{
              ...glassPanelStyle(0.74, 26),
              position: 'absolute',
              left: 960 - 290,
              top: 540 - 70,
              width: 580,
              padding: '30px 34px',
              display: 'flex',
              alignItems: 'center',
              gap: 28,
              transform: `scale(${1 - 0.035 * press})`,
              borderColor: press > 0.1 ? 'rgba(255,212,133,0.75)' : 'rgba(255,255,255,0.18)',
            }}
          >
            <LanternMark size={92} />
            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
              <div style={{ fontFamily: FONTS.sans, fontSize: 34, fontWeight: 600, color: COLORS.text }}>alpine_express.mkv</div>
              <div style={{ fontFamily: FONTS.mono, fontSize: 22, color: COLORS.textMuted }}>4K HDR10 · HEVC</div>
            </div>
          </div>
          <ClickRing x={cx} y={cy} t={ramp(frame, 16, 27)} />
          <Cursor x={cx} y={cy} press={press} />
        </AbsoluteFill>
      ) : (
        <FilmBackdrop
          src="stills/02-train.jpg"
          durationInFrames={durationInFrames - CUT}
          scaleFrom={1.03}
          scaleTo={1.1}
          panXFrom={16}
          panXTo={-28}
          panYFrom={6}
          panYTo={-10}
          dimOverlay={dim}
          vignette={0.44}
        />
      )}

      <SceneHeadline text="Double-click. It’s playing." opacity={ramp(frame, 4, 18)} translateY={(1 - ramp(frame, 4, 18)) * 14} />

      {card > 0.005 && (
        <div
          style={{
            ...glassPanelStyle(0.8, 28),
            position: 'absolute',
            left: 96,
            top: 262,
            width: 1328,
            padding: '36px 44px 30px',
            opacity: card,
            transform: `translateY(${(1 - card) * 22}px)`,
          }}
        >
          <BenchRow index={0} start={CARD_IN + 16} frame={frame} />
          <div style={{ height: 40 }} />
          <BenchRow index={1} start={CARD_IN + 36} frame={frame} />
          <div
            style={{
              marginTop: 28,
              paddingTop: 18,
              borderTop: '1px solid rgba(255,255,255,0.12)',
              fontFamily: FONTS.sans,
              fontSize: 21,
              lineHeight: 1.35,
              color: COLORS.textMuted,
            }}
          >
            {speed.footnote}
          </div>
        </div>
      )}
    </AbsoluteFill>
  );
};
