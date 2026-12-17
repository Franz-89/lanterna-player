import type { CSSProperties } from 'react';
import { loadFont as loadInstrumentSans } from '@remotion/google-fonts/InstrumentSans';
import { loadFont as loadDMMono } from '@remotion/google-fonts/DMMono';

const instrument = loadInstrumentSans('normal', {
  weights: ['400', '500', '600', '700'],
  subsets: ['latin'],
});

const dmMono = loadDMMono('normal', {
  weights: ['400', '500'],
  subsets: ['latin'],
});

export const FONTS = {
  sans: instrument.fontFamily,
  mono: dmMono.fontFamily,
};

export const COLORS = {
  ink: '#0B0D13',
  glass: '#0C0E14',
  amber: '#FFC263',
  amberFocus: '#FFD485',
  honey: '#FA9730',
  cream: '#FFEBBD',
  glow: '#FF8720',
  inkOnAmber: '#291709',
  text: 'rgba(255, 255, 255, 0.98)',
  textDim: 'rgba(255, 255, 255, 0.74)',
  textMuted: 'rgba(255, 255, 255, 0.54)',
  vlcBar: 'rgba(180, 188, 204, 0.38)',
};

// Keep bottom ~90 px free of important text/UI (website draws its bottom bar there)
export const SAFE_BOTTOM = 112;

export const glassPanelStyle = (alpha = 0.76, radius = 18): CSSProperties => ({
  backgroundColor: `rgba(12, 14, 20, ${alpha})`,
  backgroundImage:
    'linear-gradient(180deg, rgba(255,255,255,0.14) 0%, rgba(255,255,255,0.04) 28%, rgba(255,255,255,0.0) 68%, rgba(255,255,255,0.05) 100%)',
  backdropFilter: 'blur(20px)',
  WebkitBackdropFilter: 'blur(20px)',
  borderRadius: radius,
  border: '1px solid rgba(255, 255, 255, 0.16)',
  boxShadow: [
    'inset 0 1px 0 rgba(255, 255, 255, 0.34)',
    'inset 0 -1px 0 rgba(0, 0, 0, 0.28)',
    '0 18px 46px rgba(0, 0, 0, 0.55)',
    '0 4px 14px rgba(0, 0, 0, 0.42)',
  ].join(', '),
});
