import React from 'react';
import { COLORS, FONTS } from '../theme';
import { Icon } from './PlayerBar';

export const ROW_H = 66;
export const HEAD_H = 64;
const PAD = 10;

export interface GearRowSpec {
  label: string;
  value?: string;
  checked?: boolean;
  chevron?: boolean;
  /** 0..1 hover highlight */
  hot?: number;
  dim?: boolean;
  /** A thin rule drawn above the row. */
  rule?: boolean;
  /** A switch on the right: undefined for none. */
  on?: boolean;
}

export const GearRow: React.FC<{ spec: GearRowSpec; indent?: boolean }> = ({ spec, indent = true }) => (
  <div style={{ position: 'relative' }}>
    {spec.rule && <div style={{ height: 1, margin: '6px 12px', background: 'rgba(255,255,255,0.12)' }} />}
    <div
      style={{
        height: ROW_H,
        padding: '0 16px',
        borderRadius: 14,
        display: 'flex',
        alignItems: 'center',
        gap: 14,
        fontFamily: FONTS.sans,
        fontSize: 26,
        fontWeight: 500,
        color: spec.checked ? COLORS.cream : spec.dim ? 'rgba(255,255,255,0.42)' : 'rgba(255,255,255,0.96)',
        background: `rgba(255,255,255,${0.11 * (spec.hot ?? 0)})`,
        whiteSpace: 'nowrap',
      }}
    >
      {indent && (
        <div style={{ width: 28, flex: 'none', color: COLORS.amber }}>
          {spec.checked && <Icon name="check" size={28} />}
        </div>
      )}
      <div style={{ flex: 1, minWidth: 0 }}>{spec.label}</div>
      {spec.value && (
        <div style={{ fontFamily: FONTS.mono, fontSize: 22, color: 'rgba(255,255,255,0.72)' }}>{spec.value}</div>
      )}
      {spec.on !== undefined && <Switch on={spec.on} />}
      {spec.chevron && <Icon name="chevron_right" size={30} color="rgba(255,255,255,0.7)" />}
    </div>
  </div>
);

export const Switch: React.FC<{ on: boolean; t?: number }> = ({ on, t }) => {
  const k = t ?? (on ? 1 : 0);
  return (
    <div
      style={{
        width: 52,
        height: 30,
        borderRadius: 15,
        position: 'relative',
        flex: 'none',
        background: `rgba(${Math.round(255 * k + 255 * (1 - k) * 0.3)}, ${Math.round(194 * k + 255 * (1 - k) * 0.3)}, ${Math.round(99 * k + 255 * (1 - k) * 0.3)}, ${0.3 + 0.7 * k})`,
        border: '1px solid rgba(255,255,255,0.2)',
      }}
    >
      <div
        style={{
          position: 'absolute',
          top: 3,
          left: 3 + 22 * k,
          width: 22,
          height: 22,
          borderRadius: '50%',
          background: k > 0.5 ? '#291709' : '#fff',
        }}
      />
    </div>
  );
};

export const GearHead: React.FC<{ title: string; back?: boolean }> = ({ title, back = true }) => (
  <div
    style={{
      height: HEAD_H,
      padding: '0 10px',
      display: 'flex',
      alignItems: 'center',
      gap: 8,
      fontFamily: FONTS.sans,
      fontSize: 26,
      fontWeight: 600,
      color: 'rgba(255,255,255,0.96)',
      borderBottom: '1px solid rgba(255,255,255,0.12)',
      marginBottom: 6,
    }}
  >
    {back && <Icon name="chevron_left" size={32} />}
    {title}
  </div>
);

export const pageHeight = (rows: GearRowSpec[], head: boolean): number =>
  PAD * 2 + (head ? HEAD_H + 6 : 0) + rows.length * ROW_H + rows.filter((r) => r.rule).length * 13;

/** Glass shell of the gear and similar floating panels. */
export const GlassShell: React.FC<{
  left: number;
  bottom: number;
  width: number;
  height: number;
  opacity?: number;
  children: React.ReactNode;
}> = ({ left, bottom, width, height, opacity = 1, children }) => (
  <div
    style={{
      position: 'absolute',
      left,
      bottom,
      width,
      height,
      padding: PAD,
      boxSizing: 'border-box',
      borderRadius: 26,
      background: 'rgba(11,13,19,0.92)',
      backdropFilter: 'blur(18px)',
      border: '1px solid rgba(255,255,255,0.2)',
      boxShadow: '0 18px 42px -8px rgba(0,0,0,0.78)',
      opacity,
      zIndex: 30,
      overflow: 'hidden',
    }}
  >
    {children}
  </div>
);

export const GEAR_PAD = PAD;
