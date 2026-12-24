// Builds site/media/tour-thumbs.jpg: one 160x90 thumbnail per second (taken in the middle of
// the second), 7 columns, as many rows as it takes. The page maps floor(seconds) to a tile.
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const media = path.resolve(here, '..', '..', 'site', 'media');
const seconds = 42;
const columns = 7;
const rows = Math.ceil(seconds / columns);

execFileSync(
  'ffmpeg',
  [
    '-y',
    '-loglevel',
    'error',
    '-ss',
    '0.5',
    '-i',
    path.join(media, 'tour-720.mp4'),
    '-vf',
    `fps=1,scale=160:90:flags=lanczos,tile=${columns}x${rows}`,
    '-frames:v',
    '1',
    '-q:v',
    '4',
    path.join(media, 'tour-thumbs.jpg'),
  ],
  { stdio: 'inherit' },
);
console.log(`tour-thumbs.jpg: ${columns}x${rows} tiles of 160x90`);
