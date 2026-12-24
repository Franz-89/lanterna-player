import React from 'react';
import { AbsoluteFill, interpolate } from 'remotion';
import { path, ramp, useSceneFrame } from '../anim';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { GEAR_PAD, GearHead, GearRow, GearRowSpec, GlassShell, HEAD_H, pageHeight, ROW_H } from '../components/GearPanel';
import { ClickRing, Cursor, OsdPill, SceneHeadline } from '../components/LanternaUI';
import { PlayerBar } from '../components/PlayerBar';
import { COLORS, FONTS } from '../theme';

const BAR_BOTTOM = 160;
const PANEL_W = 500;
const PANEL_LEFT = 1632 - PANEL_W;
const PANEL_BOTTOM = BAR_BOTTOM + 84 + 18;

const ROOT: GearRowSpec[] = [
  { label: 'Speed', value: 'Normal', chevron: true },
  { label: 'Audio', value: 'English', chevron: true },
  { label: 'Subtitles', value: 'English', chevron: true },
  { label: 'Chapters', chevron: true },
  { label: 'Sleep timer', chevron: true },
];
const SUBS = (second: boolean): GearRowSpec[] => [
  { label: 'Off' },
  { label: 'English', checked: true },
  { label: 'Italian' },
  { label: 'Second subtitle', value: second ? 'Italian' : 'Off', chevron: true, rule: true },
];
const SECOND = (italian: boolean): GearRowSpec[] => [
  { label: 'Off', checked: !italian },
  { label: 'English' },
  { label: 'Italian', checked: italian },
];

const rowCenterY = (rows: GearRowSpec[], head: boolean, idx: number): number => {
  const h = pageHeight(rows, head);
  const top = 1080 - PANEL_BOTTOM - h;
  const rules = rows.slice(0, idx + 1).filter((r) => r.rule).length * 13;
  return top + GEAR_PAD + (head ? HEAD_H + 6 : 0) + idx * ROW_H + rules + ROW_H / 2;
};

const Sub: React.FC<{ text: string; opacity: number; small?: boolean }> = ({ text, opacity, small }) => (
  <div
    style={{
      alignSelf: 'center',
      opacity,
      padding: small ? '8px 26px' : '10px 30px',
      borderRadius: 14,
      background: 'rgba(8,10,15,0.78)',
      border: '1px solid rgba(255,255,255,0.14)',
      fontFamily: FONTS.sans,
      fontSize: small ? 36 : 44,
      fontWeight: 500,
      color: small ? COLORS.amberFocus : '#fff',
      textShadow: '0 2px 10px rgba(0,0,0,0.7)',
      whiteSpace: 'nowrap',
    }}
  >
    {text}
  </div>
);

export const Scene03Tracks: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useSceneFrame(126, durationInFrames);
  const sceneIn = ramp(frame, 0, 8);

  const panel = ramp(frame, 10, 20) * (1 - ramp(frame, 58, 66));
  const p2 = ramp(frame, 30, 36); // subtitles page
  const p3 = ramp(frame, 48, 54); // second subtitle page
  const italian = frame >= 58;

  // Page heights for the shell (blended)
  const hRoot = pageHeight(ROOT, false);
  const hSubs = pageHeight(SUBS(false), true);
  const hSecond = pageHeight(SECOND(false), true);
  const shellH = interpolate(p3, [0, 1], [interpolate(p2, [0, 1], [hRoot, hSubs]), hSecond]);

  // Cursor
  const cursorX = 1450;
  const cursorY = path(frame, [
    [12, 560],
    [24, rowCenterY(ROOT, false, 2)],
    [38, rowCenterY(SUBS(false), true, 3)],
    [56, rowCenterY(SECOND(false), true, 2)],
    [74, rowCenterY(SECOND(true), true, 2) + 60],
  ]);
  const cx = interpolate(ramp(frame, 12, 22), [0, 1], [1760, cursorX]);
  const click = (a: number) => ramp(frame, a, a + 2) * (1 - ramp(frame, a + 3, a + 7));
  const press = Math.max(click(26), click(42), click(56));
  const cursorOpacity = ramp(frame, 12, 18) * (1 - ramp(frame, 56, 64));

  // Hover highlight
  const hotRoot = (i: number) => (i === 2 ? ramp(frame, 22, 26) : i === 1 ? ramp(frame, 14, 18) * (1 - ramp(frame, 18, 22)) : 0);
  const rootRows = ROOT.map((r, i) => ({ ...r, hot: hotRoot(i) }));
  const subsRows = SUBS(italian).map((r, i) => ({ ...r, hot: i === 3 ? ramp(frame, 40, 44) : 0 }));
  const secondRows = SECOND(italian).map((r, i) => ({ ...r, hot: i === 2 && !italian ? ramp(frame, 54, 57) : 0 }));

  const enOn = ramp(frame, 62, 68);
  const itOn = ramp(frame, 66, 72);

  const h1 = ramp(frame, 6, 18) * (1 - ramp(frame, 78, 86));
  const h2 = ramp(frame, 86, 96);

  const osdGen = ramp(frame, 96, 102) * (1 - ramp(frame, 110, 114));
  const osdDone = ramp(frame, 112, 118);
  
  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn }}>
      <FilmBackdrop
        src="stills/03-lighthouse.jpg"
        durationInFrames={durationInFrames}
        scaleFrom={1.02}
        scaleTo={1.08}
        panXFrom={-6}
        panXTo={-30}
        panYFrom={0}
        panYTo={-8}
        brightness={1.0}
        vignette={0.4}
      />

      <SceneHeadline text="It picks your audio and subtitles." opacity={h1} translateY={(1 - h1) * 14} />
      <SceneHeadline text="Or writes them for you." opacity={h2} translateY={(1 - h2) * 14} />

      {/* Subtitles: the line, and a second one in another language above it */}
      <div
        style={{
          position: 'absolute',
          left: 0,
          right: 0,
          bottom: BAR_BOTTOM + 84 + 14,
          display: 'flex',
          flexDirection: 'column',
          gap: 10,
          zIndex: 10,
        }}
      >
        <Sub text="La luce non si spegne finché la nebbia non svanisce." opacity={itOn} small />
        <Sub text="Keep the lamp burning until the fog clears." opacity={enOn} />
      </div>

      <PlayerBar
        kind="video"
        elapsed="12:07"
        total="1:42:30"
        progress={0.118}
        buffered={0.2}
        chapters={[0.1, 0.24, 0.38, 0.49, 0.61, 0.73, 0.86]}
        subOn={frame >= 62}
        gearOpen={panel > 0.3}
        bottom={BAR_BOTTOM}
      />

      {panel > 0.01 && (
        <GlassShell left={PANEL_LEFT} bottom={PANEL_BOTTOM} width={PANEL_W} height={shellH} opacity={panel}>
          <div style={{ position: 'relative', height: '100%' }}>
            <div style={{ position: 'absolute', inset: 0, opacity: 1 - p2, pointerEvents: 'none' }}>
              {rootRows.map((r) => (
                <GearRow key={r.label} spec={r} indent={false} />
              ))}
            </div>
            <div style={{ position: 'absolute', inset: 0, opacity: p2 * (1 - p3) }}>
              <GearHead title="Subtitles" />
              {subsRows.map((r) => (
                <GearRow key={r.label} spec={r} />
              ))}
            </div>
            <div style={{ position: 'absolute', inset: 0, opacity: p3 }}>
              <GearHead title="Second subtitle" />
              {secondRows.map((r) => (
                <GearRow key={r.label} spec={r} />
              ))}
            </div>
          </div>
        </GlassShell>
      )}

      <OsdPill text="Generating subtitles…" centerX={1330} opacity={osdGen} translateY={(1 - osdGen) * -8} />
      <OsdPill text="Subtitles generated" centerX={1330} opacity={osdDone} translateY={(1 - osdDone) * -8} />

      <ClickRing x={cx} y={cursorY} t={Math.max(ramp(frame, 26, 36), 0) < 1 && frame < 40 ? ramp(frame, 27, 37) : frame < 56 ? ramp(frame, 43, 53) : ramp(frame, 57, 67)} />
      <Cursor x={cx} y={cursorY} press={press} opacity={cursorOpacity} />
    </AbsoluteFill>
  );
};
