import React from 'react';
import { AbsoluteFill, interpolate } from 'remotion';
import { fmtClock, path, ramp, useSceneFrame } from '../anim';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { OsdPill, SceneHeadline } from '../components/LanternaUI';
import { Icon, PlayerBar } from '../components/PlayerBar';
import { glassPanelStyle, COLORS, FONTS } from '../theme';

const PANEL_W = 600;
const PANEL_X = 1920 - 40 - PANEL_W;
const BAR_W_PX = PANEL_X - 24 - 64; // room left of the panel
const BAR_SCALE = 1.4;
const BAR_W = BAR_W_PX / BAR_SCALE;
const BAR_CX = 32 + BAR_W_PX / 2 + 8;
const BAR_BOTTOM = 160;

const EPISODES = [
  'S01E01 · Dust',
  'S01E02 · Mile Marker',
  'S01E03 · Heat Haze',
  'S01E04 · Night Drive',
  'S01E05 · Sunrise',
  'S01E06 · The Long Way',
  'S01E07 · Last Light',
];
const ROW = 84;

const TOTAL = 52 * 60 + 40;

export const Scene05Series: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useSceneFrame(132, durationInFrames);
  const sceneIn = ramp(frame, 0, 8);

  const panel = ramp(frame, 8, 22);
  const resumed = frame >= 28;
  const osd = ramp(frame, 28, 34) * (1 - ramp(frame, 66, 72));

  // Position: resume at 41:18, tick on, then a jump to the end of the episode
  const pos = path(
    frame,
    [
      [0, 0],
      [27, 0],
      [28, 41 * 60 + 18],
      [64, 41 * 60 + 18 + 36],
      [66, 41 * 60 + 18 + 36],
      [84, TOTAL - 14],
      [132, TOTAL],
    ],
    (t) => t,
  );
  const shownPos = frame < 28 ? 0 : pos;

  // Next episode button
  const btnIn = ramp(frame, 86, 96);
  const fill = ramp(frame, 96, 126, 0, 1, (t) => t);
  const nextPlaying = frame >= 128;
  const cur = nextPlaying ? 2 : 1;

  const barOpacity = 1;

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn }}>
      <FilmBackdrop
        src="stills/04-desert.jpg"
        durationInFrames={durationInFrames}
        scaleFrom={1.02}
        scaleTo={1.08}
        panXFrom={0}
        panXTo={-24}
        panYFrom={4}
        panYTo={-8}
        vignette={0.4}
      />

      <SceneHeadline text="The folder is the playlist." opacity={ramp(frame, 6, 18)} translateY={(1 - ramp(frame, 6, 18)) * 14} />

      {/* Playlist panel */}
      <div
        style={{
          ...glassPanelStyle(0.9, 26),
          position: 'absolute',
          left: PANEL_X,
          top: 160,
          width: PANEL_W,
          padding: '10px 14px 18px',
          boxSizing: 'border-box',
          opacity: panel,
          transform: `translateX(${(1 - panel) * 36}px)`,
          zIndex: 25,
        }}
      >
        <div
          style={{
            height: 78,
            display: 'flex',
            alignItems: 'center',
            padding: '0 14px',
            fontFamily: FONTS.sans,
            fontSize: 30,
            fontWeight: 600,
            color: COLORS.text,
            borderBottom: '1px solid rgba(255,255,255,0.12)',
            marginBottom: 8,
          }}
        >
          <div style={{ flex: 1 }}>Playlist</div>
          <Icon name="close" size={30} color="rgba(255,255,255,0.7)" />
        </div>
        {EPISODES.map((e, i) => {
          const active = i === cur;
          return (
            <div
              key={e}
              style={{
                height: ROW,
                display: 'flex',
                alignItems: 'center',
                gap: 16,
                padding: '0 16px',
                borderRadius: 16,
                fontFamily: FONTS.sans,
                fontSize: 29,
                fontWeight: active ? 600 : 500,
                color: active ? COLORS.cream : 'rgba(255,255,255,0.88)',
                background: active ? 'rgba(255,194,99,0.16)' : 'transparent',
                boxShadow: active ? 'inset 0 0 0 1.5px rgba(255,194,99,0.45)' : undefined,
              }}
            >
              <div style={{ width: 32, color: COLORS.amber }}>{active && <Icon name="play_arrow" size={32} />}</div>
              <div style={{ whiteSpace: 'nowrap' }}>{e}</div>
            </div>
          );
        })}
      </div>

      <OsdPill text="Resumed from 41:18" centerX={1050} opacity={osd} translateY={(1 - osd) * -8} />

      {/* Next episode: an amber button that fills while the countdown runs */}
      {btnIn > 0.01 && (
        <div
          style={{
            position: 'absolute',
            right: 1920 - (BAR_CX + (BAR_W * BAR_SCALE) / 2),
            bottom: BAR_BOTTOM + 84 + 22,
            width: 330,
            height: 68,
            borderRadius: 34,
            overflow: 'hidden',
            opacity: btnIn * (1 - ramp(frame, 128, 132)),
            transform: `translateY(${(1 - btnIn) * 14}px)`,
            background: `linear-gradient(180deg, ${COLORS.cream} 0%, ${COLORS.amber} 34%, ${COLORS.amber} 66%, ${COLORS.honey} 100%)`,
            boxShadow: '0 0 0 1.5px rgba(255,255,255,0.35) inset, 0 10px 28px rgba(0,0,0,0.55)',
            zIndex: 24,
          }}
        >
          {/* The countdown: a lighter wash grows from the left, the label stays dark on top. */}
          <div style={{ position: 'absolute', left: 0, top: 0, bottom: 0, width: `${fill * 100}%`, background: 'rgba(255,255,255,0.28)' }} />
          <div
            style={{
              position: 'absolute',
              inset: 0,
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              fontFamily: FONTS.sans,
              fontSize: 30,
              fontWeight: 600,
              color: COLORS.ink,
            }}
          >
            Next episode
          </div>
        </div>
      )}

      <PlayerBar
        kind="video"
        width={BAR_W}
        centerX={BAR_CX}
        bottom={BAR_BOTTOM}
        scale={BAR_SCALE}
        opacity={barOpacity}
        elapsed={fmtClock(shownPos)}
        total={fmtClock(TOTAL)}
        progress={shownPos / TOTAL}
        buffered={Math.min(1, shownPos / TOTAL + 0.08)}
        chapters={[0.12, 0.31, 0.47, 0.66, 0.84]}
        playing
      />
    </AbsoluteFill>
  );
};
