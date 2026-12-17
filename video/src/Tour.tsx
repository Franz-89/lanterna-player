import React from 'react';
import { AbsoluteFill, Audio, interpolate, Sequence, staticFile, useCurrentFrame } from 'remotion';
import { Scene01Intro } from './scenes/Scene01Intro';
import { Scene02Speed } from './scenes/Scene02Speed';
import { Scene03Tracks } from './scenes/Scene03Tracks';
import { Scene04Resume } from './scenes/Scene04Resume';
import { Scene05Playlist } from './scenes/Scene05Playlist';
import { Scene06Seek } from './scenes/Scene06Seek';
import { Scene07KeysPip } from './scenes/Scene07KeysPip';
import { Scene08EndCard } from './scenes/Scene08EndCard';
import { COLORS } from './theme';

export const TOUR_DURATION_FRAMES = 1260; // 42.0 s @ 30 fps

export const Tour: React.FC = () => {
  const frame = useCurrentFrame();

  // Gentle tail fade in the final 15 frames so audio ends cleanly at 42.0 s
  const audioVolume = interpolate(
    frame,
    [TOUR_DURATION_FRAMES - 15, TOUR_DURATION_FRAMES],
    [1, 0],
    { extrapolateLeft: 'clamp', extrapolateRight: 'clamp' },
  );

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink }}>
      {/* Music only — no voice */}
      <Audio src={staticFile('music.mp3')} volume={audioVolume} />

      {/* 1. 0.0–4.3 s: Lantern beam, dust, wordmark, tagline */}
      <Sequence from={0} durationInFrames={128}>
        <Scene01Intro durationInFrames={128} />
      </Sequence>

      {/* 2. 4.0–10.7 s: Double-click -> instant train playback -> speed comparison */}
      <Sequence from={120} durationInFrames={202}>
        <Scene02Speed durationInFrames={202} />
      </Sequence>

      {/* 3. 10.4–16.3 s: Auto audio & subtitle track menu + bottom-centre subtitle */}
      <Sequence from={312} durationInFrames={176}>
        <Scene03Tracks durationInFrames={176} />
      </Sequence>

      {/* 4. 16.0–20.7 s (musical lift): Resumed at 41:18 OSD + timecode jump */}
      <Sequence from={480} durationInFrames={142}>
        <Scene04Resume durationInFrames={142} />
      </Sequence>

      {/* 5. 20.4–25.7 s: Folder playlist thumbnail row + cut to next film */}
      <Sequence from={612} durationInFrames={160}>
        <Scene05Playlist durationInFrames={160} />
      </Sequence>

      {/* 6. 25.5–30.7 s: Seek bar with chapters & live hover preview */}
      <Sequence from={764} durationInFrames={158}>
        <Scene06Seek durationInFrames={158} />
      </Sequence>

      {/* 7. 30.5–36.3 s: Keyboard keycaps + OSD rhythm, then PiP mini window & return */}
      <Sequence from={914} durationInFrames={176}>
        <Scene07KeysPip durationInFrames={176} />
      </Sequence>

      {/* 8. 36.0–42.0 s: End card on ink, glow, fade to black */}
      <Sequence from={1080} durationInFrames={180}>
        <Scene08EndCard durationInFrames={180} />
      </Sequence>
    </AbsoluteFill>
  );
};
