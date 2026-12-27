# Convert: choose the size of pictures and videos

Status: approved. All the logic stays in core; the apps only draw and forward.

## Why

The Convert panel makes files lighter through quality only. A photo of 48 megapixels or a 4K video meant for a message, a site or a mail is still far larger than needed, and a PNG cannot be made lighter at all, because it has no quality to lower. Choosing a smaller size solves both without another program.

## Goals

- A **Size** choice for pictures and one for videos, beside format and quality.
- It works on many files at once, and also when the format stays the same.
- The same behaviour and look on Windows, macOS and Linux.

## Not included

- Enlarging, stretching or cropping. The photo editor already crops.
- A size in the photo editor.
- Codec, bitrate or frame rate settings.
- Background removal and the eraser: separate designs, both in the photo editor, one picture at a time.

## What the user sees

A new row under Quality, for pictures and for videos:

```
Pictures (5)
[JPG*] [PNG ] [WebP] ...
Quality
[ High* | Medium | Small file ]
Size
[Original] [4K] [1080p*] [720p] [Custom]
Longest side: 1920 px

Size, with Custom chosen
[Original] [4K] [1080p] [720p] [Custom*]
[ - ]  Longest side: 1600 px  [ + ]
```

- The default is Original: whoever does not touch the row gets what 1.1.0 does.
- The choice is remembered, one for pictures and one for videos.
- The row shows for formats with no quality too (PNG, TIFF), and is hidden for "Sound only".
- Custom moves over a list of common sizes: 320, 480, 640, 800, 1024, 1200, 1280, 1600, 1920, 2048, 2560, 3000, 3840, 5120, 7680.

## Rules

1. **The size is the longest side of the picture as it is seen**, after its rotation: 4K is 3840, 1080p is 1920, 720p is 1280. Portrait files need no other rule.
2. Proportions stay. Nothing is ever enlarged: a file already within the size keeps its own.
3. A file that must become smaller is never skipped as "already in this format", not even at High or in a lossless format. A file already within the size follows today's rules, so it can still be skipped. The one exception is a video that keeps its own size (rule 8): asked in its own format at High, it is skipped as it would be with Original.
4. A video that must become smaller is always encoded, also at High. Its sound is still copied where it is today. Its sides are even numbers.
5. Animated GIF and WebP files that stay animated are made smaller frame by frame. A GIF made from a video keeps its limit of 480 pixels in width, or less if the size asks for it.
6. Format limits are checked on the new size: a picture too large for WebP can be converted when the size brings it within the limit.
7. Originals are only read and no existing file is replaced, as today.
8. A video whose colours cannot go through the scaler is converted at its own size, and the panel says so before the start. The same holds for Dolby Vision with no base, which only a copy keeps; in its own format at High such a file is skipped as "already in this format".

## How it is built

- **Choice:** a size joins format and quality for each kind of file, in core. Planning, copy or encode, limits, memory and the estimate of the space needed all use the new size; the cost of decoding stays that of the source.
- **Pictures:** made smaller by core after decoding and before the metadata is written, so that the dimensions written in the file are the new ones. Averages are taken in linear light and with the transparency applied, at 8 and 16 bits, so that thin bright lines do not darken and edges get no halo. A cancel is answered while it works. The print resolution (DPI) stays as it was.
- **Videos:** one step in the existing `ffmpeg` filter chain, after the rotation. The limit on the bitrate and the estimate of the file size shrink with the area.
- **Panel:** defined once in core and drawn by the three apps with the buttons they already have.
- **Settings:** new keys of their own. Adding the size to the existing keys would make an older version forget format and quality.
- **Languages:** the new texts in all ten.

## Approaches

| Approach | For | Against |
|---|---|---|
| **A. Fixed sizes, and Custom with - and + over a list** (proposed) | uses the buttons the panel already has; no typing errors; works with keyboard and screen readers as they are | an exact number such as 1733 cannot be asked for |
| B. Fixed sizes, and Custom with a number to type | any size | Lanterna has no text field today: a new control on three systems, with focus, keys, errors and screen readers |
| C. A percentage (75%, 50%, 25%) | simple to build | in a mixed list each file comes out at a different size, which does not help who has a limit to respect |

## Checks

- Plans: within and over the size, same format, High and lossless, portrait and rotated files, unknown size.
- Pictures: size and metadata read back for each format; transparency, 16 bit, wide gamut, animations; memory and cancel with large batches.
- Videos: landscape, portrait with rotation, HDR, pixels that are not square, odd sides, 360 degrees, image subtitles in MKV.
- The panel tried live on macOS and Linux. Windows needs a try on a real PC.

## To verify while building

- That a 360 degree video is still recognised as such once made smaller.
- That image subtitles copied into an MKV stay in the right place over a smaller picture.
- Which way of making pictures smaller is fastest at the quality wanted, measured on photos of 12 and 48 megapixels.
