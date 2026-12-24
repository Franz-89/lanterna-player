import React from 'react';
import { COLORS, FONTS } from '../theme';
import { ICONS } from './icons';

export const Icon: React.FC<{ name: string; size?: number; color?: string; rotate?: number; style?: React.CSSProperties }> = ({
  name,
  size = 20,
  color = 'currentColor',
  rotate = 0,
  style,
}) => (
  <svg
    width={size}
    height={size}
    viewBox="0 -960 960 960"
    fill={color}
    style={{ display: 'block', flex: 'none', transform: rotate ? `rotate(${rotate}deg)` : undefined, ...style }}
  >
    <path d={ICONS[name]} />
  </svg>
);

export type BarKind = 'video' | 'picture' | 'model';

export interface PlayerBarProps {
  kind?: BarKind;
  /** Width of the bar in dip before scaling (the apps cap it at 960). */
  width?: number;
  scale?: number;
  /** Centre of the bar, in video pixels. */
  centerX?: number;
  /** Distance from the bottom of the frame to the bottom of the bar, in video pixels. */
  bottom?: number;
  opacity?: number;
  playing?: boolean;
  elapsed?: string;
  total?: string;
  progress?: number;
  buffered?: number;
  /** Chapter borders as fractions of the seek bar. */
  chapters?: number[];
  subOn?: boolean;
  gearOpen?: boolean;
  /** Ids of buttons that are lit (amber) and, for switches, underlined. */
  lit?: string[];
  /** Id of the button under a press right now (0..1). */
  pressed?: { id: string; amount: number } | null;
  disabled?: string[];
  /** Left edge (fraction 0..1 of the seek bar) of a hover tooltip, with its element. */
  seekTip?: React.ReactNode;
  seekTipAt?: number;
}

const glassBar: React.CSSProperties = {
  backgroundImage:
    'linear-gradient(180deg, rgba(255,255,255,0.16) 0%, rgba(255,255,255,0.045) 35%, rgba(255,255,255,0) 68%, rgba(255,255,255,0.055) 100%)',
  backgroundColor: 'rgba(12,14,20,0.82)',
  border: '1px solid rgba(255,255,255,0.26)',
  borderTopColor: 'rgba(255,255,255,0.52)',
  borderBottomColor: 'rgba(255,255,255,0.21)',
  boxShadow:
    'inset 0 1px 0 rgba(255,255,255,0.42), inset 0 0 0 1px rgba(0,0,0,0.15), 0 8px 24px -4px rgba(0,0,0,0.65), 0 2px 8px rgba(0,0,0,0.45)',
};

const Btn: React.FC<{
  id: string;
  icon: string;
  big?: boolean;
  p: PlayerBarProps;
  rotate?: number;
}> = ({ id, icon, big, p, rotate }) => {
  const lit = p.lit?.includes(id);
  const off = p.disabled?.includes(id);
  const press = p.pressed?.id === id ? p.pressed.amount : 0;
  const size = big ? 40 : 36;
  return (
    <div
      style={{
        position: 'relative',
        width: size,
        height: size,
        borderRadius: big ? 12 : 10,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        flex: 'none',
        color: lit ? COLORS.amber : 'rgba(255,255,255,0.94)',
        opacity: off ? 0.36 : 1,
        background: press > 0 ? `rgba(255,255,255,${0.1 + 0.16 * press})` : 'transparent',
      }}
    >
      <Icon name={icon} size={big ? 24 : 20} rotate={rotate} />
      {lit && (id === 'sub' || id === 'turntable' || id === 'wireframe') && (
        <div
          style={{
            position: 'absolute',
            left: '50%',
            bottom: 4,
            width: 16,
            height: 2,
            marginLeft: -8,
            borderRadius: 1,
            background: COLORS.amber,
          }}
        />
      )}
    </div>
  );
};

const Time: React.FC<{ text: string; w?: number }> = ({ text, w = 48 }) => (
  <div
    style={{
      flex: 'none',
      minWidth: w,
      height: 36,
      display: 'flex',
      alignItems: 'center',
      justifyContent: 'center',
      fontFamily: FONTS.mono,
      fontSize: 13,
      color: 'rgba(255,255,255,0.92)',
      fontVariantNumeric: 'tabular-nums',
    }}
  >
    {text}
  </div>
);

/** The floating bottom bar of the apps (controls-bottom-bar), drawn at `scale` times its size. */
export const PlayerBar: React.FC<PlayerBarProps> = (p) => {
  const {
    kind = 'video',
    width = 960,
    scale = 1.4,
    centerX = 960,
    bottom = 160,
    opacity = 1,
    playing = true,
    elapsed = '0:00',
    total = '0:00',
    progress = 0,
    buffered = 0,
    chapters = [],
    gearOpen = false,
  } = p;
  const timeline = kind === 'video';
  return (
    <div
      style={{
        position: 'absolute',
        left: centerX,
        bottom,
        width: timeline ? width : undefined,
        height: 60,
        transform: `translateX(-50%) scale(${scale})`,
        transformOrigin: 'bottom center',
        opacity,
        borderRadius: 30,
        padding: '0 12px',
        display: 'flex',
        alignItems: 'center',
        gap: 8,
        zIndex: 20,
        ...glassBar,
      }}
    >
      <div style={{ display: 'flex', alignItems: 'center', gap: 2 }}>
        <Btn id="prev" icon="skip_previous" p={p} />
        {kind === 'video' && <Btn id="play" icon={playing ? 'pause' : 'play_arrow'} big p={p} />}
        <Btn id="next" icon="skip_next" p={p} />
      </div>
      {kind === 'video' && (
        <>
          <Btn id="mute" icon="volume_up" p={p} />
          <Time text={elapsed} />
          <div style={{ position: 'relative', flex: '1 1 auto', height: 44, display: 'flex', alignItems: 'center' }}>
            {p.seekTip && (
              <div style={{ position: 'absolute', bottom: 40, left: `${(p.seekTipAt ?? 0) * 100}%`, transform: 'translateX(-50%)' }}>
                {p.seekTip}
              </div>
            )}
            <div
              style={{
                position: 'relative',
                width: '100%',
                height: 4,
                borderRadius: 999,
                background: 'rgba(255,255,255,0.22)',
                overflow: 'hidden',
              }}
            >
              <div style={{ position: 'absolute', inset: '0 auto 0 0', width: `${buffered * 100}%`, background: 'rgba(255,255,255,0.34)' }} />
              <div style={{ position: 'absolute', inset: '0 auto 0 0', width: `${progress * 100}%`, background: 'rgba(255,255,255,0.98)' }} />
              {chapters.map((c) => (
                <div key={c} style={{ position: 'absolute', top: 0, bottom: 0, left: `${c * 100}%`, width: 2, background: '#0c0e14' }} />
              ))}
            </div>
            <div
              style={{
                position: 'absolute',
                top: '50%',
                left: `${progress * 100}%`,
                width: 12,
                height: 12,
                margin: '-6px 0 0 -6px',
                borderRadius: '50%',
                background: COLORS.amber,
                boxShadow: '0 1px 4px rgba(0,0,0,0.6)',
              }}
            />
          </div>
          <Time text={total} w={54} />
          <div style={{ display: 'flex', alignItems: 'center', gap: 2 }}>
            <Btn id="sub" icon="closed_caption" p={{ ...p, lit: p.subOn ? [...(p.lit ?? []), 'sub'] : p.lit }} />
            <Btn id="gear" icon="settings" rotate={gearOpen ? 30 : 0} p={{ ...p, lit: gearOpen ? [...(p.lit ?? []), 'gear'] : p.lit }} />
            <Btn id="pip" icon="picture_in_picture_alt" p={p} />
            <Btn id="cast" icon="cast" p={p} />
            <Btn id="fs" icon="fullscreen" p={p} />
          </div>
        </>
      )}
      {kind === 'picture' && (
        <>
          <div style={{ width: 14 }} />
          <div style={{ display: 'flex', alignItems: 'center', gap: 2 }}>
            <Btn id="zoom" icon="zoom_in" p={p} />
            <Btn id="rotate" icon="rotate_right" p={p} />
            <Btn id="edit" icon="edit" p={p} />
            <Btn id="slideshow" icon="slideshow" p={p} />
            <Btn id="info" icon="info" p={p} />
            <Btn id="gear" icon="settings" rotate={gearOpen ? 30 : 0} p={{ ...p, lit: gearOpen ? [...(p.lit ?? []), 'gear'] : p.lit }} />
            <Btn id="fs" icon="fullscreen" p={p} />
          </div>
        </>
      )}
      {kind === 'model' && (
        <>
          <div style={{ width: 14 }} />
          <div style={{ display: 'flex', alignItems: 'center', gap: 2 }}>
            <Btn id="reset" icon="center_focus_strong" p={p} />
            <Btn id="turntable" icon="rotation_3d" p={p} />
            <Btn id="wireframe" icon="deployed_code" p={p} />
            <Btn id="info" icon="info" p={p} />
            <Btn id="gear" icon="settings" rotate={gearOpen ? 30 : 0} p={{ ...p, lit: gearOpen ? [...(p.lit ?? []), 'gear'] : p.lit }} />
            <Btn id="fs" icon="fullscreen" p={p} />
          </div>
        </>
      )}
    </div>
  );
};

/** Centre of a bar button in video pixels (the bar is centred on `centerX`), for aiming the cursor. */
export const barButtonX = (
  kind: BarKind,
  id: string,
  opts: { width?: number; scale?: number; centerX?: number } = {},
): number => {
  const { width = 960, scale = 1.4, centerX = 960 } = opts;
  if (kind === 'video') {
    const left = centerX - (width * scale) / 2;
    const fromRight: Record<string, number> = { fs: 30, cast: 68, pip: 106, gear: 144, sub: 182 };
    const fromLeft: Record<string, number> = { prev: 30, play: 70, next: 110, mute: 154 };
    return id in fromRight ? left + (width - fromRight[id]) * scale : left + (fromLeft[id] ?? 30) * scale;
  }
  const group = kind === 'picture' ? ['zoom', 'rotate', 'edit', 'slideshow', 'info', 'gear', 'fs'] : ['reset', 'turntable', 'wireframe', 'info', 'gear', 'fs'];
  const total = 12 + 74 + 8 + 14 + 8 + (group.length * 36 + (group.length - 1) * 2) + 12;
  const left = centerX - (total * scale) / 2;
  if (id === 'prev') return left + 30 * scale;
  if (id === 'next') return left + 68 * scale;
  return left + (116 + 18 + group.indexOf(id) * 38) * scale;
};
