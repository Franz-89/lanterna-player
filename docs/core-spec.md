# Lanterna core: shared product rules

The rules every app follows because they live in `lanterna-core` (`core/`). Per-app specs: [Windows](windows-app-spec.md), [macOS](macos-app-spec.md), [Linux](linux-app-spec.md). Checks for a person: [user-checks.md](user-checks.md). Code-level detail: `docs/agent/`.

## Files chosen together

Two or more files opened in one go (Open dialog, drop, file manager, command line) are a selection: they play one after another in the order received, without a setting. The parts of one recording count as one file, and files that are not media do not count.

- At the end of a file the next one of the selection starts by itself, also in picture-in-picture and while casting, when the TV gets it. Previous, Next, a click in the playlist panel and shuffle move inside the selection and do not end it.
- After the last file playback stays on its last frame; with Repeat folder the selection starts again.
- Repeat file, a sleep timer that ends with the file and a next episode the user cancelled keep playback at the end of the file.
- A picture or a 3D model has no end, so the selection waits there; a slideshow goes on. A file that cannot be opened shows the usual error and the next one plays; a file that fails in the middle (a network share that went away) stops playback with the error.
- A question about the open file (translate it, download what it needs, delete the models) holds the next file until it is answered. An open side panel does not.
- One file opened alone has its folder as playlist and stays on its last frame, as before: the folder goes on only with Repeat folder, the next episode of a series, the sleep timer "end of the playlist" or a slideshow.

## File conversion

"Convert…" (menus and a button of the start screen) opens a panel that turns many files at once into another format. **It converts songs, videos and pictures**: sounds and the sound of videos as in [Conversion of sound](#conversion-of-sound), videos also to MP4, MKV, MOV, WebM and GIF, pictures as in [Conversion of pictures](#conversion-of-pictures).

- **The list.** It starts with the open file, or empty. Files are added with the file picker, by folder (its own files, not those of its subfolders) or by dropping them on the panel; a file added twice is listed once. Only files on this computer: web addresses, subtitles and 3D models are refused.
- **What a song becomes.** See [Conversion of sound](#conversion-of-sound).
- **What a picture becomes.** See [Conversion of pictures](#conversion-of-pictures).
- **What a video becomes.** MP4, MKV, MOV, WebM, GIF, or only its sound. At High, what already fits the new format is copied, and the panel says how many files need no encoding and lose nothing. The rest is encoded by the graphics card, or by the processor (AV1) in MP4, MKV and WebM where the card cannot; HDR is never turned into normal colours, except in a GIF, which has no other. While the computer is asked what its card encodes, the videos show "Getting ready…". A file a format cannot take is listed at the end with the reason. A GIF is of a video of 60 seconds at most, 480 wide at most, without sound.
- **What a video loses** is told before the start and counted at the end: subtitle styles, subtitles made of pictures or of another kind, the mark of forced ones, Dolby Vision, HDR (GIF), the 360 mark, camera data, other video tracks, and what sound can lose. At the end it also says how many were encoded without the graphics card, where the computer has one.
- **Where.** Beside each original, or in a folder the user chooses. A new file never replaces one: a name already taken gets " (2)", " (3)" and so on. Originals are only read. When a folder cannot be written the panel asks for another one.
- **The batch.** Several files at once (for pictures and songs, the logical processors but a sixth of them, and at least one, left free: 10 of 12; at most 32), at a priority a little below normal; the computer does not sleep by itself. A file that fails is listed with its reason and the others go on; a full disk stops the batch. Cancel keeps the files already made and removes the unfinished ones, and so does the next batch after a crash. A sleep timer set to shut the computer down that ends while a batch runs, or is about to, pauses playback, says that the computer will shut down when the conversion ends, and waits; once no batch runs (finished, failed files, full disk or cancelled) the usual 30 s question starts from its full time, and a batch started while the question is open closes it and the timer waits again. While it waits, resuming playback, setting another timer, choosing another sleep action and everything that cancels the countdown cancel it; a batch that starts during the question after another action was chosen cancels too. An answer never shuts down over a batch: the timer waits again. Suspend, pause and close do not wait. While a suspend or shutdown is pending (question open or shutdown waiting) the computer does not sleep by itself, and a countdown whose deadline was missed because the computer slept ends as cancelled where the app's clock counts that time (Windows). While casting, play on the TV does not count as resuming; with something that cannot be paused the wait cancels itself after 2 s and the computer stays on.
- **The panel is not needed** while the batch runs: closed, the result is announced on screen. Closing the window asks first; the end of the session (log out, shutdown) stops the batch without asking.
- **The size.** Pictures and videos keep their size, or get a longest side of 3840 (4K), 1920 (1080p), 1280 (720p) or one of a list from 320 to 7680 (Custom). It is measured on the picture as it is seen, proportions stay and nothing is made larger. Sound has no size, and neither has a video that gives only its sound. A video whose colours cannot be scaled keeps its size, and so does Dolby Vision with no base where it is copied (elsewhere it is refused, as with Original); the panel says so before the start.
- **Remembered:** the format, the quality and the size of each kind, and the chosen folder.
- **Speed.** A batch of sound may take at most 10% longer than the same `ffmpeg` commands run by hand, as many at once. For pictures, more at once is not slower than fewer at once, within the noise of the measure, up to the limit; `convert_bench` also reports the batch against the time of the pictures converted one at a time, divided by how many run at once, as a comparison and not a bound.

## Pictures

The image viewer opens still pictures and animations in the player window, with the controls of a photo instead of those of a video. The format list is `IMAGE_EXTENSIONS` in `core/src/media/formats.rs`; content decides the format, the extension only when a format has no signature.

- **Opening.** Any route that opens a video opens a picture: Open, drag and drop, command line, "Open with", recent files of the folder. A file mpv cannot show gets the usual error notice. Camera RAW shows its embedded JPEG first and the developed picture replaces it without a jump; JPEG XL, SVG, cursors and JPEG XR are converted once and cached.
- **Mixed folders.** Opening a photo lists the photos and videos of its folder in natural order; opening a video lists only the videos, a song only the audio. A photo's motion clip is not an entry of its own. Dropping several files makes one playlist of them; with audio among them the pictures are left out, since they are usually album covers.
- **Keys.** Left and Right: previous and next. Space: slideshow. Z: fit or actual size. + and -: zoom by 1.25. Ctrl+0 (Command+0 on macOS): fit. R and Shift+R: rotate a quarter turn. I: information panel. L: motion clip. E: edit. Double click: full screen. The wheel zooms by 1.2 per notch at the pointer; a drag moves an enlarged picture, otherwise the window.
- **Bar.** Previous, Next, Play/Pause (animations only), time and seek (animations longer than 10 seconds), Zoom, Rotate, Edit (still pictures), Motion (only with a clip), Slideshow, Info, Settings, Full screen. Narrow windows hide items in a fixed order.
- **Zoom.** A picture is shown fitted: big ones shrink, small ones are never enlarged. Zooming out ends at fit; the maximum is at least 8 times. Every load and every rotation starts at fit.
- **Slideshow.** A picture stays for the interval (setting, 1 to 3600 seconds, default 5), at least one pass of its animation. A video in the folder plays to its end. At the end of the list the slideshow wraps when repeat is on, otherwise stops. Zoom, pan and rotation restart the wait. Next and Previous keep it running.
- **360 photos.** A picture with panorama metadata opens as a 360 view with the keys and gestures of 360 video; Zoom and Rotate of the bar are off there.
- **Motion photos.** A phone photo with a clip (Google, Samsung, iPhone Live Photo with its `.mov`, HEIF and AVIF) offers Motion: it plays the clip once with sound and shows the photo again.
- **HDR photos.** A photo with a gain map (a JPEG, or the HEIC of an iPhone) is shown in HDR on a screen that reports headroom; on any other screen, and in screenshots and copies, it is the SDR picture.
- **Information panel.** Name, format, dimensions, file size, frames, date taken, camera, lens, exposure, focal length, and whether the photo has a place. Coordinates are never shown. The panel reads the metadata without decoding the picture.
- **Editing.** E, the Edit button or the menu opens a panel beside a still picture: crop with fixed shapes, straighten, turn and mirror; exposure, contrast, highlights, shadows; automatic white, gray point, temperature, tint, saturation; levels and curves; effects and vignette; Enhance. Every change shows at once, with undo, redo, reset and a comparison with the original. "Save a copy" writes a new file beside the original; "Overwrite" asks first, says what the new file would lose, and is refused where something could not be kept (RAW, gain map, motion photo). JPEG, HEIC and RAW give a JPEG, everything else a PNG; a HEIC with transparency gives a PNG too. The transparency of a HEIC or AVIF stays in the new file, turned and cropped with the picture, though the view and the preview show such a picture opaque; where it cannot be read, the new file is saved without it and that is said. Another file, another panel or closing the window asks about unsaved changes. Nothing of the editor is loaded before it opens.
- **Remembered state.** Nothing is remembered for a picture: no resume position, recent entry, rotation or zoom. A turned JPEG, HEIC or TIFF is saved in the file instead.
- **Rotation of a JPEG, HEIC or TIFF.** The turn is written in the file a moment after the last key or click, without a new compression, so other programs show it too. A read-only, changed or damaged file, and one that cannot be changed safely (a stereo HEIC, a BigTIFF), stays as it was: the view stays turned and a notice says that the rotation was not saved. A TIFF is saved only under a `.tif` or `.tiff` name. Other formats (AVIF included), animations and the 360 view turn on the view only.
- **Power.** A still picture lets the display sleep; a slideshow, a playing animation or a motion clip keeps it awake like a video.
- **Not supported.** Casting a picture to a TV; JPEG XR outside Windows; reading a gain map inside AVIF, or inside a HEIC that is not an iPhone's; HDR output on Linux; editing animations, EXR, Radiance, DPX and PFM.

## Conversion of sound

Songs and the sound of videos can be saved as new files; the originals are only read. They are made in the panel of [File conversion](#file-conversion).

- **Formats.** MP3, M4A (AAC), FLAC, ALAC, Opus, OGG (Vorbis), WAV and AIFF, as far as the app's `ffmpeg` can write them. A video gives its sound.
- **Too long.** An AIFF cannot say a size over 4 GiB (83 minutes of 24-bit 5.1 at 48 kHz): a file that would pass it is not converted, and the reason says it is too long for the format. The other formats hold any length.
- **Quality.** High, Medium or Small for the formats that lose something: MP3 at the variable qualities 0, 2 and 5 of LAME, M4A at 256, 192 and 128 kbit/s, Opus at 192, 128 and 80 kbit/s (these two figures are for stereo and follow the number of channels), OGG at the qualities 8, 6 and 3. FLAC, ALAC, WAV and AIFF have no choice.
- **What is left as it is.** A file already in the chosen format is skipped at High, and at any quality of a lossless one. Where the sound is already what the format holds, it is copied and not encoded again.
- **Which track.** Of the file that is open in the player, every part of a split recording included, the sound track being heard; of any other file the default track, else the first. A video with no sound is not converted.
- **Where.** Beside the original or in a chosen folder, under the same name; a name that is taken gets a number. No file is replaced.
- **What the new file keeps.** The usual tags (title, artist, album, album artist, track, disc, date, genre, composer, comment, lyrics; every value of one that has several, joined by `;`), the cover, the chapters and the language of the track. Other information goes along where the new format has room for it: not all of it fits in M4A or WAV, and that is not told.
- **What can be lost,** told before the start and counted at the end: the cover (WAV, pictures a format cannot hold, and one that cannot be read as a picture), the chapters (FLAC and WAV; more than 255 in MP3 and AIFF), sound channels (MP3 has two at most; another format that cannot hold a layout folds it into 5.1) and some information (usual tags a format has no place for).
- **A damaged file** is converted as far as it can be read, and the end of the batch counts it: a new file may then be shorter than its original. This is looked for in songs of FLAC, WAV, AIFF and M4A, whose length can be trusted; damage in an MP3, an Ogg or Opus file, a video or a recording is not told.
- **A sound that starts after the picture** gets silence up to its start, so the new file lasts as long as the film and its chapters fall where they do in the film. Into WAV, AIFF and FLAC the sound is therefore encoded, sample for sample, even where it could be copied. Where the sound is copied, no silence can be added: MP3 and OGG at High keep the copy, as encoding again would lose quality, and their chapters move to the sound; M4A, ALAC and Opus keep the start of an MKV or MP4; the copy of a TS is shorter by the delay, as is that of a FLAC which only a copy keeps whole (32-bit samples, or channels a new FLAC cannot hold). A track that starts past the first minute or the first 100 MB of its file may not be found, and then gets no silence. A sound that starts before the picture is not cut.

## Conversion of pictures

Pictures can be saved as new files; the originals are only read. They are made in the panel of [File conversion](#file-conversion).

- **Formats.** JPG, PNG, WebP, AVIF, TIFF, BMP, GIF, TGA and QOI, from every picture Lanterna opens but the ones below.
- **Quality.** High, Medium or Small for JPG, WebP and AVIF; the others have no choice.
- **What is left as it is.** A file already in the chosen format is skipped; a JPG, WebP or AVIF only at High, else it is made again. One larger than the chosen size is always made again.
- **What the new file keeps.** The pixels upright, at full size or at the chosen one; the colour profile where the format holds one; date, place and the other EXIF in JPG, PNG, WebP, AVIF and TIFF; transparency in PNG, WebP, AVIF, TIFF, TGA, QOI and, on or off only, GIF.
- **Animations.** A GIF, PNG or WebP that moves stays one in GIF and WebP, with its durations and loops; in any other format its first frame is converted.
- **What can be lost,** told before the start where the headers say it and counted at the end: transparency (a white background), the light of an HDR photo, the clip of a motion photo, the frames after the first, other information, colour depth beyond 8 bits, colours beyond the 256 of a GIF.
- **Not converted,** with the reason: OpenEXR, Radiance, DPX, PFM and JPEG in CMYK; JPEG XR outside Windows; HDR pictures with a PQ or HLG curve; damaged or cut files; a picture larger than the new format holds (16383 a side for WebP, 65535 for JPG, GIF and TGA; for AVIF, beyond what the fast encoder takes, more than 24 megapixels).
- **Speed and memory.** Several pictures at once, within an eighth of the memory of the computer (1 to 4 GiB); a picture that needs more runs alone.

## Command line

`lanterna convert`, `info`, `subtitles` and `transcribe` run with no window, on the three systems, whether or not the player is open; files and no command open the player. They use the engines, formats, qualities, models and caches of the app.

- **For scripts.** The files made are the only thing on standard output; progress and messages go to standard error. `--json` prints one JSON document at the end, `--quiet` shows no progress. Exit codes: 0 done (a file already in the format counts as done), 1 something failed, 2 wrong usage, 130 stopped. Ctrl+C removes what is half written.
- **Safe.** Originals are only read and no file is replaced. A transcript or a translation is only saved, never printed. The settings of the app are read and never written.
- **Downloads** are asked on the terminal with names and sizes; without a terminal nothing is downloaded unless `--yes` is given. An old model is never deleted.
- **Same result every time:** `convert` starts from high quality and original size, not from the last choice of the panel.

## File associations

Every app registers Lanterna for the video, audio and picture extensions of the core lists so that it is offered in "Open with" and in the system's default-apps list. Lanterna never makes itself the default for a type and never changes the user's choice. SVG, SVGZ and PSD, which another program normally edits, are in "Open with" only on Windows.

## 3D models

The format list is `MODEL_EXTENSIONS` in `core/src/media/formats.rs`; what only one app does is in its own spec.

- Opens OBJ, STL, PLY, glTF, GLB, FBX, 3MF, USD (`.usd`, `.usda`, `.usdc`, `.usdz`) and Blender files, to look at only: nothing in the file is ever changed. A `.blend` is made ready by the user's own Blender, when one is installed, in the background (scripts off, 5 minutes at most, the file that was open stays open and plays meanwhile, "Blender is preparing this file…" is shown); without Blender, or if it fails, the starting mesh of the file is shown with a notice that names the modifiers that are not applied. Thumbnails never start Blender: they use the picture the file carries, else the starting mesh.
- A model never goes through mpv: it is read in core and drawn on the graphics card, and it opens in a few milliseconds when it is small. Nothing is drawn while nothing moves.
- Mouse, keys and buttons are the same on the three apps: turn, move, zoom at the pointer, first view, turntable, wireframe, full screen, previous and next file.
- **Layers.** Besides colour the viewer draws relief (normal and bump maps), metal and roughness, glow (emissive) and baked shadows (occlusion). Colour, relief, metal, glow and shadows are layers that can be switched on and off one by one (keys 1 to 5, the Layers submenu of the menu, the gear). Only the layers the file really has are offered; a file with none has the gear off.
- With colour off the model is neutral grey clay, but transparent parts keep their shape. Switching a layer redraws at once; its textures load after the mesh shows, and only when the layer is on (a layer that is off at open costs nothing).
- The gear lists the layers as switches and stays open while you choose. Every layer is on when the first model opens; the next model opens with the choice made last, until the app closes (nothing is saved).
- Information shows format, triangles, vertices, points, parts, textures, file size and the files that are missing. A model that misses its materials or textures still opens.
- **Point clouds.** A PLY without faces (ascii or binary, also a Gaussian splat file, drawn as plain coloured points), an OBJ with vertices and no faces, and the points of a glTF are drawn as small round dots in their own colours, lit like a surface when the file has normals, a soft grey ramp along the up axis when it has neither (a cloud whose colours are all the same gets that colour times the ramp; with the Colour layer off a cloud without normals keeps the ramp). A dot is at least a pixel and a half and grows with the density of the cloud. Up to 33 million points open; while the view moves (drag, wheel, keys) a big cloud shows an even sample of it, 250 thousand to 3 million points depending on how fast the frames come, and the whole cloud comes back a moment after the view stops. The wireframe switch, key and menu entry are off for a model with no triangles.
- glTF files that require an extension Lanterna does not know, and files that hold only lines are refused with a notice that names the reason; what was playing goes on. Draco and meshopt compressed glTF files, and WebP and KTX2 (Basis Universal) textures, are read. Animations are ignored: the model shows still. FBX models show in their stored pose, with hidden nodes left out. A 3MF shows every object of its build plate, with the colours and textures it names (a slicer project gets its filament colours); encrypted 3MF packages are refused, and beam lattices and slices alone are refused with their name.
- **Associations.** Every system offers Lanterna for the 3D formats and never makes it the default.

## Transcript of an audio file

The text of an audio file and its translation, in a panel under the compact player: to read while listening, copy and save.

- **Only when asked.** Nothing is transcribed, translated or downloaded by itself; the settings that automate subtitles do not count here. The first use names what it downloads, with the size, and waits for a yes. Everything stays on the computer. Only files on the computer are transcribed, not addresses.
- **Engine.** The same engines, models and settings as the subtitles of films. While a transcript run uses the models, no automatic subtitle run takes its place.
- **Text.** Kept for each audio stream and spoken language, so it shows again when the file is reopened. Stop keeps what is done and Continue goes on. Another spoken language can be chosen, also after the end.
- **Lines.** At most about 120 characters or 12 seconds, cut at the end of a sentence, else at a comma, else between words.
- **Translation.** The language is chosen from ten (Italian, English, French, German, Spanish, Brazilian Portuguese, Japanese, Korean, Simplified Chinese, Russian) and remembered, apart from the languages of film subtitles. A translation asked for while the text is still growing follows it. It can be shown or hidden.
- **Reading.** The line being heard is marked and followed; a click on a line jumps to it. While a TV plays the file, no run starts and the ones at work stop.
- **Copy and save.** Plain text or SRT, with the translation while it is shown.
