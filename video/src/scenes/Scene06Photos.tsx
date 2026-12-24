import React from 'react';
import { AbsoluteFill, Img, interpolate, staticFile } from 'remotion';
import { path, ramp, rampIO, useSceneFrame } from '../anim';
import { ClickRing, Cursor, SceneHeadline } from '../components/LanternaUI';
import { barButtonX, Icon, PlayerBar } from '../components/PlayerBar';
import { COLORS, FONTS, glassPanelStyle } from '../theme';

const PANEL_X = 1344;
const PANEL_W = 552;
const PANEL_TOP = 24;
const PANEL_H = 916;
const INNER_X = PANEL_X + 30;
const INNER_W = PANEL_W - 60;
const TAB_Y = PANEL_TOP + 76;
const CONTENT_Y = TAB_Y + 64 + 16;
const BAR_BOTTOM = 160;
const BAR_Y = 1080 - BAR_BOTTOM - 42;

const PHOTOS = ['stills/05-ocean.jpg', 'stills/03-lighthouse.jpg', 'stills/04-desert.jpg'];
const TILT = 3.2;

const TABS = ['Crop', 'Light', 'Color', 'Curves', 'Effects'] as const;
type Tab = (typeof TABS)[number];
const tabX = (i: number) => PANEL_X + 10 + ((i + 0.5) * (PANEL_W - 20)) / 5;

const SLIDER_H = 108;
const sliderTrackY = (top: number) => top + 44 + 28;
const sliderKnobX = (frac: number) => INNER_X + 14 + frac * (INNER_W - 28);

const Slider: React.FC<{ top: number; name: string; value: string; frac: number; fine?: boolean }> = ({ top, name, value, frac }) => (
  <div style={{ position: 'absolute', left: INNER_X, width: INNER_W, top, height: SLIDER_H }}>
    <div
      style={{
        height: 44,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'space-between',
        fontFamily: FONTS.sans,
        fontSize: 26,
        fontWeight: 500,
        color: 'rgba(255,255,255,0.94)',
      }}
    >
      <span>{name}</span>
      <span style={{ fontFamily: FONTS.mono, fontSize: 24, color: 'rgba(255,255,255,0.78)' }}>{value}</span>
    </div>
    <div style={{ position: 'absolute', left: 14, right: 14, top: 44 + 28 - 3, height: 6, borderRadius: 3, background: 'rgba(255,255,255,0.22)' }}>
      <div
        style={{
          position: 'absolute',
          left: `${Math.min(0.5, frac) * 100}%`,
          width: `${Math.abs(frac - 0.5) * 100}%`,
          height: '100%',
          borderRadius: 3,
          background: COLORS.amber,
        }}
      />
    </div>
    <div
      style={{
        position: 'absolute',
        left: 14 + frac * (INNER_W - 28) - 13,
        top: 44 + 28 - 13,
        width: 26,
        height: 26,
        borderRadius: '50%',
        background: COLORS.amber,
        boxShadow: '0 2px 6px rgba(0,0,0,0.6)',
      }}
    />
  </div>
);

const Chip: React.FC<{ label: string; w: number; x: number; y: number; on?: boolean; h?: number; icon?: string; lit?: boolean }> = ({ label, w, x, y, on, h = 56, icon, lit }) => (
  <div
    style={{
      position: 'absolute',
      left: x,
      top: y,
      width: w,
      height: h,
      borderRadius: 14,
      display: 'flex',
      alignItems: 'center',
      justifyContent: 'center',
      gap: 10,
      fontFamily: FONTS.sans,
      fontSize: 25,
      fontWeight: 500,
      color: on || lit ? COLORS.cream : 'rgba(255,255,255,0.94)',
      background: on ? 'rgba(255,194,99,0.2)' : lit ? 'rgba(255,255,255,0.18)' : 'rgba(255,255,255,0.08)',
      boxShadow: on ? 'inset 0 0 0 1.5px rgba(255,194,99,0.6)' : 'inset 0 0 0 1px rgba(255,255,255,0.1)',
    }}
  >
    {icon && <Icon name={icon} size={28} />}
    {label}
  </div>
);

// Same writing as the app: positive values carry a sign, zero has none.
const fmtSigned = (v: number, d: number, unit = '') => {
  const text = Math.abs(v).toFixed(d);
  const zero = Number(text) === 0;
  return `${zero ? '' : v < 0 ? '-' : '+'}${text}${unit}`;
};

export const Scene06Photos: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useSceneFrame(174, durationInFrames);
  const sceneIn = ramp(frame, 0, 8);

  // Which photo: steps at 20-30 and 40-50
  const toB = rampIO(frame, 20, 30);
  const toC = rampIO(frame, 40, 50);
  const index = toC > 0.5 ? 2 : toB > 0.5 ? 1 : 0;
  void index;

  // Editor
  const edit = rampIO(frame, 60, 74);
  const tab: Tab = frame < 78 ? 'Light' : frame < 110 ? 'Crop' : frame < 134 ? 'Light' : 'Color';
  const straighten = ramp(frame, 82, 106, 0, -TILT, (t) => 1 - Math.pow(1 - t, 2));
  const exposure = ramp(frame, 114, 130, 0, 0.6);
  const temp = ramp(frame, 138, 154, 0, 0.4);
  const wipe = rampIO(frame, 156, 176);
  const comparing = frame >= 154;

  const regionW = interpolate(edit, [0, 1], [1920, PANEL_X - 24]);
  const rw = regionW * interpolate(edit, [0, 1], [1, 0.84]);
  const rh = (rw * 9) / 16;
  const rcx = regionW / 2;
  const rcy = interpolate(edit, [0, 1], [540, 520]);

  const theta = TILT + straighten;
  const cover = (deg: number) => {
    const a = (Math.abs(deg) * Math.PI) / 180;
    return Math.cos(a) + (16 / 9) * Math.sin(a);
  };

  const filterEdited = `brightness(${(1 + 0.32 * exposure).toFixed(3)}) contrast(${(1 + 0.06 * exposure).toFixed(3)}) saturate(${(1 + 0.12 * temp).toFixed(3)})`;

  const photoStyle = (i: number): React.CSSProperties => {
    const t = i === 0 ? 1 - toB : i === 1 ? toB * (1 - toC) : toC;
    const shift = i === 0 ? -toB * 90 : i === 1 ? (1 - toB) * 90 - toC * 90 : (1 - toC) * 90;
    return { opacity: t, transform: `translateX(${shift}px)` };
  };

  const photoLayer = (src: string, extra: React.CSSProperties, rot = 0, filter?: string, overlayWarm = 0) => (
    <div style={{ position: 'absolute', inset: 0, overflow: 'hidden', ...extra }}>
      <Img
        src={staticFile(src)}
        style={{
          width: '100%',
          height: '100%',
          objectFit: 'cover',
          transform: `rotate(${rot}deg) scale(${rot === 0 ? 1 : cover(rot)})`,
          filter,
        }}
      />
      {overlayWarm > 0 && (
        <div style={{ position: 'absolute', inset: 0, background: '#ff9a2e', mixBlendMode: 'soft-light', opacity: 0.8 * overlayWarm }} />
      )}
    </div>
  );

  // Cursor
  const nextX = barButtonX('picture', 'next');
  const editX = barButtonX('picture', 'edit');
  const compareX = INNER_X + (INNER_W / 4) * 3.5;
  const FOOT_Y = PANEL_TOP + PANEL_H - 22 - 68 - 12 - 30;
  const cursor = {
    x: path(frame, [
      [0, 1180],
      [14, nextX],
      [38, nextX],
      [56, editX],
      [58, editX],
      [74, tabX(0)],
      [80, INNER_X + INNER_W * 0.5 + 14],
      [106, sliderKnobX(0.5 + straighten / 90)],
      [108, tabX(1)],
      [114, tabX(1)],
      [116, sliderKnobX(0.5 + exposure / 4)],
      [130, sliderKnobX(0.5 + exposure / 4)],
      [134, tabX(2)],
      [140, tabX(2)],
      [142, sliderKnobX(0.5 + temp / 2)],
      [154, sliderKnobX(0.5 + temp / 2)],
      [160, compareX],
    ]),
    y: path(frame, [
      [0, 800],
      [14, BAR_Y],
      [56, BAR_Y],
      [74, TAB_Y + 32],
      [80, sliderTrackY(CONTENT_Y + 258)],
      [106, sliderTrackY(CONTENT_Y + 258)],
      [108, TAB_Y + 32],
      [114, TAB_Y + 32],
      [116, sliderTrackY(CONTENT_Y + 84)],
      [130, sliderTrackY(CONTENT_Y + 84)],
      [134, TAB_Y + 32],
      [140, TAB_Y + 32],
      [142, sliderTrackY(CONTENT_Y + 84)],
      [154, sliderTrackY(CONTENT_Y + 84)],
      [160, FOOT_Y],
    ]),
  };
  const click = (a: number) => ramp(frame, a, a + 2) * (1 - ramp(frame, a + 3, a + 7));
  const dragging = (frame >= 82 && frame <= 106) || (frame >= 116 && frame <= 130) || (frame >= 142 && frame <= 154) ? 1 : 0;
  const press = Math.max(click(18), click(38), click(58), click(76), click(110), click(136), dragging);
  const ringT = frame < 30 ? ramp(frame, 19, 29) : frame < 50 ? ramp(frame, 39, 49) : frame < 70 ? ramp(frame, 59, 69) : frame < 90 ? ramp(frame, 77, 87) : frame < 130 ? ramp(frame, 111, 121) : ramp(frame, 137, 147);
  const ringXY = frame < 50 ? [nextX, BAR_Y] : frame < 70 ? [editX, BAR_Y] : frame < 100 ? [tabX(0), TAB_Y + 32] : frame < 130 ? [tabX(1), TAB_Y + 32] : [tabX(2), TAB_Y + 32];

  const sliders = (): React.ReactNode => {
    if (tab === 'Crop') {
      return (
        <>
          <div style={{ position: 'absolute', left: INNER_X, top: CONTENT_Y, fontFamily: FONTS.sans, fontSize: 25, color: 'rgba(255,255,255,0.7)' }}>Shape</div>
          {['Free', 'Original', '1:1'].map((l, i) => (
            <Chip key={l} label={l} on={i === 0} w={(INNER_W - 20) / 3} x={INNER_X + i * ((INNER_W - 20) / 3 + 10)} y={CONTENT_Y + 40} />
          ))}
          {['4:3', '3:2', '16:9'].map((l, i) => (
            <Chip key={l} label={l} w={(INNER_W - 20) / 3} x={INNER_X + i * ((INNER_W - 20) / 3 + 10)} y={CONTENT_Y + 106} />
          ))}
          <Chip label="Landscape" w={(INNER_W - 10) / 2} x={INNER_X} y={CONTENT_Y + 182} />
          <Chip label="Portrait" w={(INNER_W - 10) / 2} x={INNER_X + (INNER_W - 10) / 2 + 10} y={CONTENT_Y + 182} />
          <Slider top={CONTENT_Y + 258} name="Straighten" value={fmtSigned(straighten, 1, '°')} frac={0.5 + straighten / 90} />
          <Chip label="" icon="rotate_left" w={(INNER_W - 20) / 3} x={INNER_X} y={CONTENT_Y + 384} />
          <Chip label="" icon="rotate_right" w={(INNER_W - 20) / 3} x={INNER_X + (INNER_W - 20) / 3 + 10} y={CONTENT_Y + 384} />
          <Chip label="" icon="flip" w={(INNER_W - 20) / 3} x={INNER_X + 2 * ((INNER_W - 20) / 3 + 10)} y={CONTENT_Y + 384} />
        </>
      );
    }
    if (tab === 'Light') {
      return (
        <>
          <Chip label="Enhance" w={INNER_W} x={INNER_X} y={CONTENT_Y} h={64} />
          <Slider top={CONTENT_Y + 84} name="Exposure" value={fmtSigned(exposure, 2)} frac={0.5 + exposure / 6} />
          <Slider top={CONTENT_Y + 84 + SLIDER_H} name="Contrast" value="0" frac={0.5} />
          <Slider top={CONTENT_Y + 84 + 2 * SLIDER_H} name="Highlights" value="0" frac={0.5} />
          <Slider top={CONTENT_Y + 84 + 3 * SLIDER_H} name="Shadows" value="0" frac={0.5} />
        </>
      );
    }
    return (
      <>
        <Chip label="Automatic white" w={(INNER_W - 10) / 2} x={INNER_X} y={CONTENT_Y} h={64} />
        <Chip label="Pick a gray point" w={(INNER_W - 10) / 2} x={INNER_X + (INNER_W - 10) / 2 + 10} y={CONTENT_Y} h={64} />
        <Slider top={CONTENT_Y + 84} name="Temperature" value={fmtSigned(Math.round(temp * 100), 0)} frac={0.5 + temp / 2} />
        <Slider top={CONTENT_Y + 84 + SLIDER_H} name="Tint" value="0" frac={0.5} />
        <Slider top={CONTENT_Y + 84 + 2 * SLIDER_H} name="Saturation" value="0" frac={0.5} />
      </>
    );
  };

  const wipeX = rcx - rw / 2 + wipe * rw;
  const showGrid = tab === 'Crop' && edit > 0.9 && !comparing;

  return (
    <AbsoluteFill style={{ backgroundColor: '#0b0d13', opacity: sceneIn }}>
      {/* Picture stage */}
      <div style={{ position: 'absolute', left: rcx - rw / 2, top: rcy - rh / 2, width: rw, height: rh, overflow: 'hidden' }}>
        {photoLayer(PHOTOS[0], photoStyle(0))}
        {photoLayer(PHOTOS[1], photoStyle(1))}
        {photoLayer(
          PHOTOS[2],
          photoStyle(2),
          theta,
          edit > 0.5 ? filterEdited : undefined,
          edit > 0.5 ? temp : 0,
        )}
        {comparing && (
          <div style={{ position: 'absolute', inset: 0, clipPath: `inset(0 ${rw - (wipeX - (rcx - rw / 2))}px 0 0)` }}>
            {photoLayer(PHOTOS[2], {}, TILT)}
          </div>
        )}
        {showGrid && (
          <svg width={rw} height={rh} style={{ position: 'absolute', inset: 0 }}>
            {[1, 2].map((k) => (
              <React.Fragment key={k}>
                <line x1={(rw * k) / 3} y1={0} x2={(rw * k) / 3} y2={rh} stroke="rgba(255,255,255,0.55)" strokeWidth="1.5" />
                <line x1={0} y1={(rh * k) / 3} x2={rw} y2={(rh * k) / 3} stroke="rgba(255,255,255,0.55)" strokeWidth="1.5" />
              </React.Fragment>
            ))}
            {frame >= 82 && frame <= 108 &&
              [1, 2, 3, 4, 5].map((k) => (
                <React.Fragment key={`f${k}`}>
                  <line x1={(rw * k) / 6} y1={0} x2={(rw * k) / 6} y2={rh} stroke="rgba(255,255,255,0.22)" strokeWidth="1" />
                  <line x1={0} y1={(rh * k) / 6} x2={rw} y2={(rh * k) / 6} stroke="rgba(255,255,255,0.22)" strokeWidth="1" />
                </React.Fragment>
              ))}
            <rect x={2} y={2} width={rw - 4} height={rh - 4} fill="none" stroke="#fff" strokeWidth="3" />
            {[
              [2, 2, 1, 1],
              [rw - 2, 2, -1, 1],
              [2, rh - 2, 1, -1],
              [rw - 2, rh - 2, -1, -1],
            ].map(([x, y, dx, dy], i) => (
              <path key={i} d={`M${x + dx * 46} ${y} L${x} ${y} L${x} ${y + dy * 46}`} fill="none" stroke={COLORS.amberFocus} strokeWidth="8" strokeLinecap="round" strokeLinejoin="round" />
            ))}
          </svg>
        )}
      </div>

      {comparing && wipe > 0 && wipe < 1 && (
        <>
          <div
            style={{
              position: 'absolute',
              left: wipeX - 2,
              top: rcy - rh / 2,
              width: 4,
              height: rh,
              background: '#fff',
              boxShadow: '0 0 18px rgba(0,0,0,0.6)',
            }}
          />
          <div
            style={{
              position: 'absolute',
              left: wipeX - 22,
              top: rcy - 22,
              width: 44,
              height: 44,
              borderRadius: '50%',
              background: '#fff',
              boxShadow: '0 4px 16px rgba(0,0,0,0.6)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              color: '#111',
            }}
          >
            <Icon name="compare" size={28} />
          </div>
        </>
      )}

      <SceneHeadline text="Your photos too, with an editor." opacity={ramp(frame, 6, 18)} translateY={(1 - ramp(frame, 6, 18)) * 14} />

      <PlayerBar
        kind="picture"
        centerX={interpolate(edit, [0, 1], [960, regionW / 2])}
        bottom={BAR_BOTTOM}
        disabled={edit > 0.5 ? ['zoom', 'rotate', 'slideshow'] : []}
        lit={edit > 0.5 ? ['edit'] : []}
        pressed={frame >= 18 && frame < 26 ? { id: 'next', amount: 1 } : frame >= 38 && frame < 46 ? { id: 'next', amount: 1 } : frame >= 58 && frame < 66 ? { id: 'edit', amount: 1 } : null}
      />

      {/* Editor panel */}
      {edit > 0.005 && (
        <div
          style={{
            ...glassPanelStyle(0.94, 28),
            position: 'absolute',
            left: PANEL_X,
            top: PANEL_TOP,
            width: PANEL_W,
            height: PANEL_H,
            opacity: edit,
            transform: `translateX(${(1 - edit) * 60}px)`,
            zIndex: 30,
          }}
        >
          <div
            style={{
              position: 'absolute',
              left: 30,
              top: 0,
              right: 30,
              height: 76,
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              fontFamily: FONTS.sans,
              fontSize: 32,
              fontWeight: 600,
              color: COLORS.text,
            }}
          >
            Edit picture
            <Icon name="close" size={32} color="rgba(255,255,255,0.7)" />
          </div>
        </div>
      )}
      {edit > 0.005 && (
        <div style={{ position: 'absolute', inset: 0, opacity: edit, transform: `translateX(${(1 - edit) * 60}px)`, zIndex: 31 }}>
          {/* tabs */}
          <div style={{ position: 'absolute', left: PANEL_X + 10, width: PANEL_W - 20, top: TAB_Y, height: 64, display: 'flex' }}>
            {TABS.map((t) => {
              const on = t === tab;
              return (
                <div
                  key={t}
                  style={{
                    flex: 1,
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'center',
                    fontFamily: FONTS.sans,
                    fontSize: 24,
                    fontWeight: on ? 600 : 500,
                    color: on ? COLORS.cream : 'rgba(255,255,255,0.78)',
                    borderBottom: on ? `4px solid ${COLORS.amber}` : '4px solid rgba(255,255,255,0.1)',
                  }}
                >
                  {t}
                </div>
              );
            })}
          </div>
          {sliders()}
          {/* footer */}
          <div style={{ position: 'absolute', left: INNER_X, width: INNER_W, top: FOOT_Y - 30 - 0, height: 60, display: 'flex', gap: 10 }}>
            {[
              ['undo', false],
              ['redo', false],
              ['restart_alt', false],
              ['compare', comparing],
            ].map(([name, lit]) => (
              <div
                key={name as string}
                style={{
                  flex: 1,
                  borderRadius: 14,
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  background: lit ? 'rgba(255,194,99,0.22)' : 'rgba(255,255,255,0.08)',
                  boxShadow: lit ? 'inset 0 0 0 1.5px rgba(255,194,99,0.6)' : 'inset 0 0 0 1px rgba(255,255,255,0.1)',
                  color: lit ? COLORS.cream : 'rgba(255,255,255,0.9)',
                }}
              >
                <Icon name={name as string} size={30} />
              </div>
            ))}
          </div>
          <div style={{ position: 'absolute', left: INNER_X, width: INNER_W, top: FOOT_Y + 42, height: 68, display: 'flex', gap: 10 }}>
            <div
              style={{
                flex: 1.3,
                borderRadius: 16,
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                fontFamily: FONTS.sans,
                fontSize: 27,
                fontWeight: 600,
                color: COLORS.inkOnAmber,
                background: `linear-gradient(180deg, ${COLORS.amberFocus}, ${COLORS.honey})`,
              }}
            >
              Save a copy
            </div>
            <div
              style={{
                flex: 1,
                borderRadius: 16,
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                fontFamily: FONTS.sans,
                fontSize: 27,
                fontWeight: 500,
                color: 'rgba(255,255,255,0.94)',
                background: 'rgba(255,255,255,0.08)',
                boxShadow: 'inset 0 0 0 1px rgba(255,255,255,0.14)',
              }}
            >
              Overwrite
            </div>
          </div>
        </div>
      )}

      <ClickRing x={ringXY[0]} y={ringXY[1]} t={ringT} />
      <Cursor x={cursor.x} y={cursor.y} press={press} opacity={ramp(frame, 2, 8) * (1 - ramp(frame, 164, 172))} />
    </AbsoluteFill>
  );
};
