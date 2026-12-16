import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const videoDir = path.resolve(__dirname, '..');
const mediaDir = path.resolve(videoDir, '..', 'site', 'media');
const outDir = path.resolve(videoDir, 'out');
const remotionCli = path.join(videoDir, 'node_modules', '@remotion', 'cli', 'remotion-cli.js');

fs.mkdirSync(mediaDir, { recursive: true });
fs.mkdirSync(outDir, { recursive: true });

const renderGlFlags = process.platform === 'win32' ? ['--gl=angle', '--concurrency=8'] : [];
const stillGlFlags = process.platform === 'win32' ? ['--gl=angle'] : [];

const run = (cmd, args) => {
  console.log(`\n> ${cmd} ${args.join(' ')}`);
  execFileSync(cmd, args, { cwd: videoDir, stdio: 'inherit' });
};

const raw1080 = path.join(outDir, 'tour-1080-raw.mp4');
const final1080 = path.join(mediaDir, 'tour-1080.mp4');
const final720 = path.join(mediaDir, 'tour-720.mp4');
const finalPoster = path.join(mediaDir, 'tour-poster.jpg');

// 1. Render high-quality 1080p intermediate with Remotion (mandatory Windows ANGLE + concurrency=8)
run(process.execPath, [
  remotionCli,
  'render',
  'src/index.ts',
  'Tour',
  raw1080,
  ...renderGlFlags,
  '--codec=h264',
  '--pixel-format=yuv420p',
  '--crf=18',
  '--audio-codec=aac',
  '--audio-bitrate=160k',
  '--overwrite',
]);

// Produce final web-ready 1080p H.264 (strict yuv420p, faststart, AAC, comfortably under 12 MB)
run('ffmpeg', [
  '-y',
  '-i',
  raw1080,
  '-vf',
  'scale=out_color_matrix=bt709:out_range=tv,format=yuv420p',
  '-c:v',
  'libx264',
  '-pix_fmt',
  'yuv420p',
  '-color_range',
  'tv',
  '-colorspace',
  'bt709',
  '-color_primaries',
  'bt709',
  '-color_trc',
  'bt709',
  '-crf',
  '24',
  '-preset',
  'medium',
  '-c:a',
  'copy',
  '-movflags',
  '+faststart',
  final1080,
]);

// 2. Produce 720p mobile version (1280x720, strict yuv420p, faststart, AAC audio, target < 6 MB)
run('ffmpeg', [
  '-y',
  '-i',
  raw1080,
  '-vf',
  'scale=1280:720:flags=lanczos:out_color_matrix=bt709:out_range=tv,format=yuv420p',
  '-c:v',
  'libx264',
  '-pix_fmt',
  'yuv420p',
  '-color_range',
  'tv',
  '-colorspace',
  'bt709',
  '-color_primaries',
  'bt709',
  '-color_trc',
  'bt709',
  '-crf',
  '25',
  '-preset',
  'medium',
  '-c:a',
  'aac',
  '-b:a',
  '128k',
  '-movflags',
  '+faststart',
  final720,
]);

// 3. Render 1920x1080 poster frame (Scene 3: lighthouse + Lanterna glass tracks overlay + subtitle)
run(process.execPath, [
  remotionCli,
  'still',
  'src/index.ts',
  'Tour',
  finalPoster,
  '--frame=412',
  ...stillGlFlags,
  '--image-format=jpeg',
  '--jpeg-quality=82',
  '--overwrite',
]);

for (const file of [final1080, final720, finalPoster]) {
  const bytes = fs.statSync(file).size;
  console.log(`Output: ${file} (${(bytes / 1_000_000).toFixed(2)} MB / ${(bytes / (1024 * 1024)).toFixed(2)} MiB)`);
}
