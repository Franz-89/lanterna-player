import React from 'react';
import { AbsoluteFill, Img, interpolate, staticFile, useCurrentFrame } from 'remotion';
import { path, ramp, rampIO } from '../anim';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { GearHead, GearRow, GlassShell, pageHeight } from '../components/GearPanel';
import { ClickRing, Cursor, SceneHeadline } from '../components/LanternaUI';
import { barButtonX, Icon, PlayerBar } from '../components/PlayerBar';
import { COLORS, FONTS } from '../theme';

const STILL = 'stills/05-ocean.jpg';
const BAR_BOTTOM = 160;
const BAR_Y = 1080 - BAR_BOTTOM - 42;

// final place of the window: scaled copy of the whole picture
const WIN_S = 0.34;
const WIN_CX = 450;
const WIN_CY = 560;

const TV = { x: 800, y: 270, w: 700, h: 394 };
const PHONE = { x: 1540, y: 262, w: 330, h: 590 };

const Phone: React.FC<{ progress: number; elapsed: string; playing: boolean }> = ({ progress, elapsed, playing }) => (
  <div
    style={{
      position: 'absolute',
      left: PHONE.x,
      top: PHONE.y,
      width: PHONE.w,
      height: PHONE.h,
      borderRadius: 48,
      background: '#0b0c10',
      border: '3px solid #2b2d36',
      boxShadow: '0 30px 70px rgba(0,0,0,0.65), inset 0 0 0 2px #14151b',
      overflow: 'hidden',
    }}
  >
    <div style={{ position: 'absolute', left: PHONE.w / 2 - 44, top: 12, width: 88, height: 10, borderRadius: 5, background: '#1b1c23' }} />
    <div style={{ padding: '44px 22px 0', fontFamily: FONTS.sans }}>
      <div style={{ fontSize: 24, fontWeight: 600, color: COLORS.text, marginBottom: 14 }}>golden_swell.mkv</div>
      <div style={{ position: 'relative', width: '100%', height: 170, borderRadius: 14, overflow: 'hidden' }}>
        <Img src={staticFile(STILL)} style={{ width: '100%', height: '100%', objectFit: 'cover' }} />
      </div>
      <div style={{ marginTop: 26, height: 8, borderRadius: 4, background: 'rgba(255,255,255,0.18)', position: 'relative' }}>
        <div style={{ width: `${progress * 100}%`, height: '100%', borderRadius: 4, background: COLORS.amber }} />
        <div style={{ position: 'absolute', left: `${progress * 100}%`, top: -8, width: 24, height: 24, marginLeft: -12, borderRadius: '50%', background: COLORS.amber }} />
      </div>
      <div style={{ marginTop: 14, display: 'flex', justifyContent: 'space-between', fontFamily: FONTS.mono, fontSize: 20, color: 'rgba(255,255,255,0.78)' }}>
        <span>{elapsed}</span>
        <span>1:42:30</span>
      </div>
      <div style={{ marginTop: 28, display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
        <div style={{ width: 56, height: 56, borderRadius: 28, background: 'rgba(255,255,255,0.1)', display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: 22, fontWeight: 600, color: '#fff' }}>−10</div>
        <div style={{ width: 84, height: 84, borderRadius: 42, background: `linear-gradient(180deg, ${COLORS.amberFocus}, ${COLORS.honey})`, display: 'flex', alignItems: 'center', justifyContent: 'center', color: COLORS.inkOnAmber }}>
          <Icon name={playing ? 'pause' : 'play_arrow'} size={50} />
        </div>
        <div style={{ width: 56, height: 56, borderRadius: 28, background: 'rgba(255,255,255,0.1)', display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: 22, fontWeight: 600, color: '#fff' }}>+10</div>
      </div>
      <div style={{ marginTop: 34, display: 'flex', alignItems: 'center', gap: 14, color: 'rgba(255,255,255,0.86)' }}>
        <Icon name="volume_up" size={34} />
        <div style={{ flex: 1, height: 8, borderRadius: 4, background: 'rgba(255,255,255,0.18)' }}>
          <div style={{ width: '62%', height: '100%', borderRadius: 4, background: '#fff' }} />
        </div>
      </div>
    </div>
  </div>
);

export const Scene08Cast: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useCurrentFrame();
  const sceneIn = ramp(frame, 0, 8);

  const popup = ramp(frame, 16, 24) * (1 - ramp(frame, 34, 40));
  const casting = frame >= 32;
  const pull = rampIO(frame, 38, 58);
  const s = interpolate(pull, [0, 1], [1, WIN_S]);
  const cx = interpolate(pull, [0, 1], [960, WIN_CX]);
  const cy = interpolate(pull, [0, 1], [540, WIN_CY]);
  const radius = interpolate(pull, [0, 1], [0, 36]);

  const tvIn = ramp(frame, 44, 58);
  const fly = rampIO(frame, 58, 78);
  const phoneIn = ramp(frame, 70, 86);
  const tap = ramp(frame, 98, 100) * (1 - ramp(frame, 101, 106));
  const jumped = frame >= 100;
  const progress = jumped ? 0.12 + 0.0 + 0.002 * 10 + 0.0 : 0.118;
  const elapsed = jumped ? '12:17' : '12:07';

  const rows = [{ label: 'Living room TV', checked: frame >= 30 }, { label: 'Search again' }];
  const popupH = pageHeight(rows, true);

  const castX = barButtonX('video', 'cast');
  const rowY = 1080 - (BAR_BOTTOM + 84 + 18) - popupH + 10 + 70 + 33;
  const cursor = {
    x: path(frame, [
      [0, 1500],
      [10, castX],
      [16, castX],
      [26, 1450],
      [36, 1450],
    ]),
    y: path(frame, [
      [0, 700],
      [10, BAR_Y],
      [16, BAR_Y],
      [26, rowY],
      [36, rowY],
    ]),
  };
  const click = (a: number) => ramp(frame, a, a + 2) * (1 - ramp(frame, a + 3, a + 7));

  // finger on the phone
  const fingerX = PHONE.x + PHONE.w - 70;
  const fingerY = PHONE.y + 400;

  // the flying picture: from the window to the TV screen
  const winScreen = { x: WIN_CX - (1920 * WIN_S) / 2, y: WIN_CY - (1080 * WIN_S) / 2, w: 1920 * WIN_S, h: 1080 * WIN_S };
  const fx = interpolate(fly, [0, 1], [winScreen.x, TV.x + 14]);
  const fy = interpolate(fly, [0, 1], [winScreen.y, TV.y + 14]);
  const fw = interpolate(fly, [0, 1], [winScreen.w, TV.w - 28]);
  const fh = interpolate(fly, [0, 1], [winScreen.h, TV.h - 28]);

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink, opacity: sceneIn }}>
      <AbsoluteFill style={{ background: 'radial-gradient(ellipse 70% 62% at 50% 52%, rgba(34,38,52,0.85) 0%, rgba(11,13,19,1) 76%)' }} />

      {/* TV */}
      <div style={{ position: 'absolute', left: TV.x - 14, top: TV.y - 14, width: TV.w + 28, height: TV.h + 28, borderRadius: 16, background: '#05060a', boxShadow: '0 30px 70px rgba(0,0,0,0.65), inset 0 0 0 2px #23252e', opacity: tvIn, overflow: 'hidden' }}>
        <Img src={staticFile(STILL)} style={{ position: 'absolute', left: 14, top: 14, width: TV.w, height: TV.h, objectFit: 'cover', opacity: ramp(frame, 76, 80) }} />
      </div>
      <div style={{ position: 'absolute', left: TV.x + TV.w / 2 - 90, top: TV.y + TV.h + 14, width: 180, height: 14, borderRadius: 7, background: '#14151b', opacity: tvIn }} />
      <div
        style={{
          position: 'absolute',
          left: TV.x,
          width: TV.w,
          top: TV.y + TV.h + 44,
          textAlign: 'center',
          fontFamily: FONTS.sans,
          fontSize: 28,
          fontWeight: 500,
          color: COLORS.cream,
          opacity: ramp(frame, 78, 88),
        }}
      >
        Casting to Living room TV · playing
      </div>

      {/* The window (scales down once the cast starts) */}
      <div
        style={{
          position: 'absolute',
          left: cx - 960,
          top: cy - 540,
          width: 1920,
          height: 1080,
          transform: `scale(${s})`,
          borderRadius: radius,
          overflow: 'hidden',
          boxShadow: pull > 0 ? '0 0 0 3px rgba(255,255,255,0.16), 0 30px 70px rgba(0,0,0,0.6)' : undefined,
          clipPath: pull > 0 ? undefined : undefined,
        }}
      >
        <div style={{ position: 'absolute', inset: 0, opacity: 1 - 0.55 * ramp(frame, 76, 86) }}>
          <FilmBackdrop src={STILL} durationInFrames={durationInFrames} scaleFrom={1.02} scaleTo={1.06} panXFrom={0} panXTo={-14} vignette={0.4} />
        </div>
        <PlayerBar
          kind="video"
          bottom={BAR_BOTTOM}
          elapsed="12:07"
          total="1:42:30"
          progress={0.118}
          buffered={0.3}
          chapters={[0.1, 0.24, 0.38, 0.49, 0.61, 0.73, 0.86]}
          lit={casting ? ['cast'] : []}
          pressed={frame >= 14 && frame < 22 ? { id: 'cast', amount: 1 } : null}
        />
        {popup > 0.01 && (
          <GlassShell left={1632 - 500} bottom={BAR_BOTTOM + 84 + 18} width={500} height={popupH} opacity={popup}>
            <GearHead title="Cast to TV" back={false} />
            {rows.map((r, i) => (
              <GearRow key={r.label} spec={{ ...r, hot: i === 0 && frame > 28 && frame < 38 ? 1 : 0 }} />
            ))}
          </GlassShell>
        )}
      </div>
      <SceneHeadline text="On your TV. From your phone." opacity={ramp(frame, 6, 18)} translateY={(1 - ramp(frame, 6, 18)) * 14} />

      {/* The picture on its way to the TV */}
      {fly > 0 && fly < 1 && (
        <div style={{ position: 'absolute', left: fx, top: fy, width: fw, height: fh, borderRadius: 10, overflow: 'hidden', boxShadow: '0 0 40px rgba(255,194,99,0.5)', zIndex: 40 }}>
          <Img src={staticFile(STILL)} style={{ width: '100%', height: '100%', objectFit: 'cover' }} />
        </div>
      )}

      {/* Phone remote */}
      <div style={{ opacity: phoneIn, transform: `translateY(${(1 - phoneIn) * 80}px)` }}>
        <Phone progress={progress} elapsed={elapsed} playing />
      </div>
      <div
        style={{
          position: 'absolute',
          left: fingerX - 34,
          top: fingerY - 34,
          width: 68,
          height: 68,
          borderRadius: '50%',
          background: 'rgba(255,255,255,0.32)',
          border: '2px solid rgba(255,255,255,0.7)',
          opacity: tap,
          transform: `scale(${0.8 + 0.3 * tap})`,
          zIndex: 60,
        }}
      />

      <ClickRing x={frame < 24 ? castX : 1450} y={frame < 24 ? BAR_Y : rowY} t={frame < 24 ? ramp(frame, 15, 25) : ramp(frame, 31, 41)} />
      <Cursor x={cursor.x} y={cursor.y} press={Math.max(click(14), click(30))} opacity={ramp(frame, 4, 9) * (1 - ramp(frame, 36, 42))} />
    </AbsoluteFill>
  );
};
