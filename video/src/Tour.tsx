import React from 'react';
import { AbsoluteFill, Audio, interpolate, Sequence, staticFile, useCurrentFrame } from 'remotion';
import { Scene01Intro } from './scenes/Scene01Intro';
import { Scene02Speed } from './scenes/Scene02Speed';
import { Scene03Tracks } from './scenes/Scene03Tracks';
import { Scene04Video360 } from './scenes/Scene04Video360';
import { Scene05Series } from './scenes/Scene05Series';
import { Scene06Photos } from './scenes/Scene06Photos';
import { Scene07Model3D } from './scenes/Scene07Model3D';
import { Scene08Cast } from './scenes/Scene08Cast';
import { Scene09EndCard } from './scenes/Scene09EndCard';
import { COLORS } from './theme';

export const TOUR_DURATION_FRAMES = 1260; // 42.0 s @ 30 fps

/** Start frame and length of every scene; each one fades in over the end of the one before. */
export const SCENES = {
  intro: { from: 0, frames: 111 }, // 0.0-3.7 s
  speed: { from: 105, frames: 165 }, // 3.5-9.0 s
  tracks: { from: 264, frames: 114 }, // 8.8-12.6 s
  video360: { from: 372, frames: 204 }, // 12.4-19.2 s (the full turn; the lift of the music at 16.0 s falls in its fastest part)
  series: { from: 570, frames: 120 }, // 19.0-23.0 s
  photos: { from: 684, frames: 150 }, // 22.8-27.8 s
  model3d: { from: 828, frames: 174 }, // 27.6-33.4 s
  cast: { from: 996, frames: 120 }, // 33.2-37.2 s
  end: { from: 1110, frames: 150 }, // 37.0-42.0 s
} as const;

export const Tour: React.FC = () => {
  const frame = useCurrentFrame();

  // Gentle tail fade in the final 15 frames so audio ends cleanly at 42.0 s
  const audioVolume = interpolate(frame, [TOUR_DURATION_FRAMES - 15, TOUR_DURATION_FRAMES], [1, 0], {
    extrapolateLeft: 'clamp',
    extrapolateRight: 'clamp',
  });

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.ink }}>
      <Audio src={staticFile('music.mp3')} volume={audioVolume} />

      <Sequence from={SCENES.intro.from} durationInFrames={SCENES.intro.frames}>
        <Scene01Intro durationInFrames={SCENES.intro.frames} />
      </Sequence>
      <Sequence from={SCENES.speed.from} durationInFrames={SCENES.speed.frames}>
        <Scene02Speed durationInFrames={SCENES.speed.frames} />
      </Sequence>
      <Sequence from={SCENES.tracks.from} durationInFrames={SCENES.tracks.frames}>
        <Scene03Tracks durationInFrames={SCENES.tracks.frames} />
      </Sequence>
      <Sequence from={SCENES.video360.from} durationInFrames={SCENES.video360.frames}>
        <Scene04Video360 durationInFrames={SCENES.video360.frames} />
      </Sequence>
      <Sequence from={SCENES.series.from} durationInFrames={SCENES.series.frames}>
        <Scene05Series durationInFrames={SCENES.series.frames} />
      </Sequence>
      <Sequence from={SCENES.photos.from} durationInFrames={SCENES.photos.frames}>
        <Scene06Photos durationInFrames={SCENES.photos.frames} />
      </Sequence>
      <Sequence from={SCENES.model3d.from} durationInFrames={SCENES.model3d.frames}>
        <Scene07Model3D durationInFrames={SCENES.model3d.frames} />
      </Sequence>
      <Sequence from={SCENES.cast.from} durationInFrames={SCENES.cast.frames}>
        <Scene08Cast durationInFrames={SCENES.cast.frames} />
      </Sequence>
      <Sequence from={SCENES.end.from} durationInFrames={SCENES.end.frames}>
        <Scene09EndCard durationInFrames={SCENES.end.frames} />
      </Sequence>
    </AbsoluteFill>
  );
};
