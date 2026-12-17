import React from 'react';
import { Composition } from 'remotion';
import { Tour, TOUR_DURATION_FRAMES } from './Tour';

export const RemotionRoot: React.FC = () => {
  return (
    <Composition
      id="Tour"
      component={Tour}
      durationInFrames={TOUR_DURATION_FRAMES}
      fps={30}
      width={1920}
      height={1080}
    />
  );
};
