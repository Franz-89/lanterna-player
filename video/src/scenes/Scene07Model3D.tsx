import React from 'react';
import { AbsoluteFill } from 'remotion';
import { path, ramp, rampIO, useSceneFrame } from '../anim';
import { GEAR_PAD, GearRow, GearRowSpec, GlassShell, pageHeight, ROW_H } from '../components/GearPanel';
import { LanternModel } from '../components/LanternModel';
import { ClickRing, Cursor, SceneHeadline } from '../components/LanternaUI';
import { barButtonX, PlayerBar } from '../components/PlayerBar';
import { COLORS } from '../theme';

const BAR_BOTTOM = 160;
const BAR_Y = 1080 - BAR_BOTTOM - 42;
const PANEL_W = 520;
const BAR_RIGHT = 960 + (354 * 1.4) / 2;
const PANEL_LEFT = BAR_RIGHT - PANEL_W;
const PANEL_BOTTOM = BAR_BOTTOM + 84 + 18;

const LAYERS = ['Color and textures', 'Relief', 'Metal and roughness', 'Glow'];

export const Scene07Model3D: React.FC<{ durationInFrames: number }> = ({ durationInFrames }) => {
  const frame = useSceneFrame(198, durationInFrames);
  const sceneIn = ramp(frame, 0, 8);

  // Glow layer: on, off at 92, on again at 118
  const glow = frame < 92 ? 1 : frame < 118 ? 1 - ramp(frame, 92, 100) : ramp(frame, 118, 128);
  const glowSwitch = frame < 92 ? 1 : frame < 118 ? 0 : 1;
  const wire = frame >= 150 && frame < 178;
  const turntable = frame >= 58;
  const panelOn = frame >= 72 && frame < 136;
  const panel = ramp(frame, 72, 82) * (1 - ramp(frame, 136, 144));

  // Orientation: a drag with inertia, then the turntable
  const drag = rampIO(frame, 14, 40);
  const inertia = ramp(frame, 40, 60, 0, 1, (t) => 1 - Math.pow(1 - t, 3));
  const spin = frame > 58 ? (frame - 58) * 1.3 : 0;
  const yaw = 20 + 85 * drag + 14 * inertia + spin;
  const pitch = 14 + 4 * Math.sin(frame / 60);

  // Wheel zoom onto the lamp and the arm for the Glow beat, out again for the wireframe turn
  const zin = rampIO(frame, 46, 80);
  const zout = ramp(frame, 138, 152);
  const zk = zin * (1 - zout);
  const zoom = 1 + 0.95 * zk;
  const shiftX = 1380 - 960;
  const shiftY = 330 - 540;

  const rows: GearRowSpec[] = LAYERS.map((l, i) => ({ label: l, on: i === 3 ? glowSwitch === 1 : true }));
  const panelH = pageHeight(rows, false);
  const panelTop = 1080 - PANEL_BOTTOM - panelH;
  const glowRowY = panelTop + GEAR_PAD + 3 * ROW_H + ROW_H / 2;
  const glowRowX = PANEL_LEFT + PANEL_W - 70;

  const turnX = barButtonX('model', 'turntable');
  const gearX = barButtonX('model', 'gear');
  const wireX = barButtonX('model', 'wireframe');
  const cur = {
    x: path(frame, [
      [0, 1500],
      [12, 1320],
      [40, 780],
      [48, 820],
      [56, turnX],
      [64, turnX],
      [70, gearX],
      [88, glowRowX],
      [102, glowRowX],
      [116, glowRowX],
      [130, gearX],
      [146, wireX],
      [174, wireX],
      [190, wireX + 120],
    ]),
    y: path(frame, [
      [0, 700],
      [12, 560],
      [40, 590],
      [48, 600],
      [56, BAR_Y],
      [64, BAR_Y],
      [70, BAR_Y],
      [88, glowRowY],
      [116, glowRowY],
      [130, BAR_Y],
      [146, BAR_Y],
      [174, BAR_Y],
      [190, BAR_Y - 80],
    ]),
  };
  const click = (a: number) => ramp(frame, a, a + 2) * (1 - ramp(frame, a + 3, a + 7));
  const dragPress = frame >= 14 && frame <= 40 ? 1 : 0;
  const press = Math.max(dragPress, click(58), click(72), click(94), click(120), click(134), click(150), click(176));
  const ring = frame < 66 ? ramp(frame, 59, 69) : frame < 100 ? ramp(frame, 73, 83) : frame < 130 ? ramp(frame, 121, 131) : frame < 170 ? ramp(frame, 151, 161) : ramp(frame, 177, 187);
  const ringXY = frame < 66 ? [turnX, BAR_Y] : frame < 100 ? [gearX, BAR_Y] : frame < 130 ? [glowRowX, glowRowY] : [wireX, BAR_Y];
  void panelOn;

  return (
    <AbsoluteFill style={{ backgroundColor: '#101013', opacity: sceneIn }}>
      <AbsoluteFill
        style={{
          background:
            'radial-gradient(ellipse 60% 70% at 50% 46%, rgba(56,50,46,1) 0%, rgba(27,27,30,1) 52%, rgba(11,11,14,1) 100%)',
        }}
      />
      <LanternModel width={1920} height={1080} yaw={yaw} pitch={pitch} glow={glow} wireframe={wire} fill={1.0}
        zoom={zoom}
        focus={zk}
        shiftX={shiftX * zk}
        shiftY={shiftY * zk}
      />

      <SceneHeadline text="Turn 3D models around." opacity={ramp(frame, 6, 18)} translateY={(1 - ramp(frame, 6, 18)) * 14} />

      <PlayerBar
        kind="model"
        bottom={BAR_BOTTOM}
        gearOpen={panel > 0.3}
        lit={[...(turntable ? ['turntable'] : []), ...(wire ? ['wireframe'] : [])]}
      />

      {panel > 0.01 && (
        <GlassShell left={PANEL_LEFT} bottom={PANEL_BOTTOM} width={PANEL_W} height={panelH} opacity={panel}>
          {rows.map((r, i) => (
            <GearRow key={r.label} spec={{ ...r, hot: i === 3 && frame > 86 && frame < 124 ? 1 : 0 }} indent={false} />
          ))}
        </GlassShell>
      )}

      <ClickRing x={ringXY[0]} y={ringXY[1]} t={ring} />
      <Cursor x={cur.x} y={cur.y} press={press} opacity={ramp(frame, 8, 14) * (1 - ramp(frame, 184, 194))} />
      <div style={{ position: 'absolute', left: 0, top: 0, color: COLORS.ink }} />
    </AbsoluteFill>
  );
};
