// Renders the poster and the three page stills of the site (site/media) from the Remotion project:
//   tour-poster.jpg       1920x1080  frame POSTER of the Tour
//   frame-playlist.jpg    1280x604   series scene: playlist beside the bar, next-episode button
//   frame-tracks.jpg      1280x604   subtitles scene: the Subtitles page of the gear panel
//   frame-seek.jpg        1280x604   SeekFrame composition: seek bar with thumbnail and chapter
import { bundle } from '@remotion/bundler';
import { renderStill, selectComposition } from '@remotion/renderer';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');
const mediaDir = path.resolve(root, '..', 'site', 'media');
const outDir = path.join(root, 'out');
fs.mkdirSync(outDir, { recursive: true });

const POSTER = 344;
const PLAYLIST = 590;
const TRACKS = 306;
// The page crops 1280x604 (2.12:1) out of the 1920x1080 frame: 1920x906 starting at this row.
const CROP_TOP = { playlist: 156, tracks: 156, seek: 174 };

const chromiumOptions = { gl: process.platform === 'win32' ? 'angle' : undefined };
const serveUrl = await bundle({ entryPoint: path.join(root, 'src', 'index.ts') });

const still = async (id, frame, output, imageFormat, jpegQuality) => {
  const composition = await selectComposition({ serveUrl, id, chromiumOptions });
  await renderStill({ composition, serveUrl, frame, output, imageFormat, jpegQuality, chromiumOptions, overwrite: true });
  console.log(`${id} frame ${frame} -> ${output}`);
};

const crop = (png, jpg, top) =>
  execFileSync(
    'ffmpeg',
    ['-y', '-loglevel', 'error', '-i', png, '-vf', `crop=1920:906:0:${top},scale=1280:604:flags=lanczos`, '-q:v', '3', jpg],
    { stdio: 'inherit' },
  );

await still('Tour', POSTER, path.join(mediaDir, 'tour-poster.jpg'), 'jpeg', 82);
for (const [name, id, frame, top] of [
  ['playlist', 'Tour', PLAYLIST, CROP_TOP.playlist],
  ['tracks', 'Tour', TRACKS, CROP_TOP.tracks],
  ['seek', 'SeekFrame', 0, CROP_TOP.seek],
]) {
  const png = path.join(outDir, `frame-${name}.png`);
  await still(id, frame, png, 'png');
  crop(png, path.join(mediaDir, `frame-${name}.jpg`), top);
}
