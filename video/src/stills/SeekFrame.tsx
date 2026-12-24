import React from 'react';
import { AbsoluteFill, Img, staticFile } from 'remotion';
import { FilmBackdrop } from '../components/FilmBackdrop';
import { Cursor } from '../components/LanternaUI';
import { PlayerBar } from '../components/PlayerBar';
import { COLORS, FONTS, glassPanelStyle } from '../theme';

const POINTER = 0.42;

/** Page still (not part of the tour): the seek bar with a frame thumbnail and the chapter under the pointer. */
export const SeekFrame: React.FC = () => {
  const tip = (
    <div style={{ ...glassPanelStyle(0.9, 16), padding: 8, width: 252 }}>
      <div style={{ width: 236, height: 133, borderRadius: 10, overflow: 'hidden', position: 'relative' }}>
        <Img src={staticFile('stills/03-lighthouse.jpg')} style={{ width: '100%', height: '100%', objectFit: 'cover' }} />
      </div>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'baseline', padding: '10px 6px 4px', fontFamily: FONTS.sans }}>
        <span style={{ fontSize: 24, fontWeight: 600, color: COLORS.amberFocus }}>Coastline</span>
        <span style={{ fontFamily: FONTS.mono, fontSize: 22, color: COLORS.text }}>32:53</span>
      </div>
    </div>
  );
  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink }}>
      <FilmBackdrop src="stills/05-ocean.jpg" durationInFrames={1} scaleFrom={1.02} scaleTo={1.02} panXFrom={0} panXTo={0} panYFrom={0} panYTo={0} vignette={0.4} flickerStrength={0} grainOpacity={0} />
      <PlayerBar
        kind="video"
        elapsed="28:12"
        total="1:42:30"
        progress={0.275}
        buffered={0.35}
        chapters={[0.1, 0.24, 0.38, 0.49, 0.61, 0.73, 0.86]}
        seekTip={tip}
        seekTipAt={POINTER}
      />
      <Cursor x={618 + POINTER * 636} y={878} />
    </AbsoluteFill>
  );
};
