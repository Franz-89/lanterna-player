# Audio transcript: design

Status: waiting for the owner's approval. Target: the release after 1.0.0.

"Owner" marks a decision the owner stated or approved. "Call" marks a decision made here, open to correction.

## Intent

- Owner: open an audio file (interview, podcast, voice memo) and get its text, with a translation, using the recognition and translation Lanterna already has for film subtitles.
- Owner: recognition and translation live in one core module that does only that and can be called from anywhere. Film subtitles and the audio transcript both use it.
- Later features (speaker recognition, karaoke) will build on the same module and the same panel. They are not part of this work.

## Goals

- Transcribe a local audio file, translate it, read it while listening, jump by clicking a phrase, copy it, save it.
- One recognition and translation module, with no knowledge of films, subtitles, tracks, the player or windows.
- The same behaviour on Windows, macOS and Linux.
- No new model and no new engine.

## Non-goals

- Speaker recognition, voice and music separation, karaoke, word-by-word timing.
- Editing the text, searching in it, selecting part of it with the mouse.
- Audio from network addresses. Only local files, as for film subtitles today.
- Showing the panel in full screen (call: the full screen audio view stays as it is; the panel is back on exit).

## What would make this a failure

- Film subtitles change behaviour, other than the split-word fix below.
- Subtitles or models already on disk are lost or downloaded again.
- Transcription starts without being asked for.
- Two copies of the recognition or translation logic.

## Approaches

Where the text appears:

- **A. Panel under the player (chosen by the owner).** The compact audio window grows downward and lists every phrase. The most work, drawn on three platforms; reusable later for speakers and karaoke.
- B. One line under the title. Quick, but the text cannot be read back or scrolled.
- C. Only a text file. Simplest, but the text loses its link with the audio.

How the common module is made (call):

- **1. `core/src/speech` becomes the common module and the subtitle parts move out (chosen).** Most of `speech` already knows nothing about the player. About 2,900 lines of subtitle code move to a new module; the engines, models, cache and their many importers stay where they are.
- 2. Move the common parts to a new module. Same result, but about 8,000 lines move and far more imports change in the three apps.
- 3. Leave `speech` as it is and call it from the audio panel. Least work now, but the module keeps its subtitle knowledge, which is what the owner asked to remove.

## Structure

```
 film subtitles                     audio transcript
 core/src/subtitles/                core/src/transcript/
 (tracks, swaps, automatic          (state of the panel, rows,
  translation, copy next to          text to copy and save)
  the video)
            \                          /
             v                        v
              core/src/speech/  (common module)
   recognition, translation, models, downloads, saved results
```

Rule: `speech` imports nothing from `subtitles`, `transcript`, `engine`, `menu`, `panels` or `settings`, nor the `Player` and `Track` re-exports of the crate root. A core test checks it. Settings keep importing model choices from `speech`, as today.

### `core/src/speech`: the common module

It stays with: whisper client, processes, engine search, servers, generation and translation loops, planner, SRT, cache, coordination, workers, install, catalog, hardware, model policy.

What changes:

1. **One entry point.** A caller makes a request and gets a session:
   - request: file, duration, index of the audio stream, spoken language or automatic, where to start from, line length, wording, and what to do when the entry is complete;
   - a second request on the same session starts the translation: source (the text being generated, or an existing text), target language;
   - the session can be told the playback position, and can be cancelled. Recognition and translation are cancelled separately.
   - answers are the events that exist today: phase, progress, text grew, finished, question. The caller reads the phrases from the saved entry.
   - a lookup answers whether a file already has saved text or a saved translation, off the UI thread.
   The part of `driver.rs` that starts, cancels and looks up becomes this entry point. The part that adds tracks to the player goes to `subtitles`.
2. **No copy next to the video.** `generation.rs`, `translation.rs` and `translate_worker.rs` call `sidecar` today. They call the request's completion step instead; subtitles pass the copy, the transcript passes nothing.
3. **`source.rs` is split.** Reading phrases from a subtitle file or stream, and the cache tags, stay. Everything that takes a `Player` or `Track` moves out.
4. **Wording comes from the caller.** The two download questions and the word "subtitle" in the translation prompt are parameters. The subtitle prompt stays exactly as it is, so film translations do not change.
5. **Line length comes from the caller.** It is a new, optional field of the request to whisper-server (`max_len`). Today Lanterna sends none and the engine applies its own limit: the longest line measured was 58 characters. Subtitles keep sending none. The transcript sends 400, so a phrase stays whole. The pinned engine accepts the field per request (tried).

Who owns what in a run (call):

- **The session owns the run:** start, cancel, the end of its servers, the exclusive right to write an entry, the count of open questions, and the check that refuses to delete models in use. Both features get these from `speech`.
- **The feature decides when:** each state machine cancels its session when the file changes, a cast begins or the app closes. That is one call, not a copy of the logic.
- **A translation that follows a growing text** (the `Follow` rule in the subtitle controller) moves into `speech` and both state machines use it.
- **One file, one feature.** The kind of the open file decides which feature is active, so the two never run together. Opening a video cancels audio work, and opening an audio file cancels subtitle work, translations included.
- **In the apps** there is one runner, one event queue and one path for dialogs, as today. Events go to the feature that started the session. The app reports the playback position to the transcript as it does to the subtitles.

### `core/src/subtitles`: film subtitles

`controller`, `driver` (player half), `auto_translate`, `sidecar` and the player half of `source` move here unchanged in behaviour. Their tests move with them, the random-order test included.

### `core/src/transcript`: audio transcript

- A small state machine, tested without a window: closed, empty, asking, downloading, transcribing, stopped (partial text), ready, failed; with translation as a second, independent state.
- The panel model: rows, heights measured by the app, scroll, focus, hit test, current phrase, footer buttons. It follows the playlist panel for scroll and focus and the settings panel for the height of wrapped text.
- Text for Copy and Save.

`MediaProfile` gets a new field, `transcript`, true only for audio. `speech` and `subtitles` stay false for audio, so nothing meant for films switches on by accident.

### Saved results

- Same folder, same format, same keys. Entries already saved for films stay valid.
- Films and audio files do not share entries, because the key comes from the file.
- The key does not change. As for subtitles today, a saved text stays valid when the model choice changes, and another spoken language makes another entry.

## Behaviour

### Opening the panel

- Call: a text button in the compact audio bar, and a "Transcript" entry in the context menu. The button is the first to go when the window is narrow. No keyboard shortcut for now.
- The window grows downward by 320 at first. With the panel open the lower edge can be dragged; the height is remembered next to the remembered width. Closing the panel brings back the 160 height.
- Windows and macOS push the window up when it would leave the screen. On Linux the compositor decides: the panel uses the height it gets.
- The panel stays open from one audio file to the next, closes when a video opens, and is closed when the app starts.

### Contents

```
┌───────────────────────────────────────────┐
│ [cover]  Interview.mp3                    │
│          ⏮ ⏯ ⏭  02:14 ━━━●────── 31:05    │
├───────────────────────────────────────────┤
│ 02:08  Where did you grow up?             │
│        Dove sei cresciuto?                │
│▶02:14  In a small town by the sea.        │
│        In una cittadina sul mare.         │
├───────────────────────────────────────────┤
│ Transcribing 34%                   [Stop] │
│ [Translate…]  [Copy]  [Save…]             │
└───────────────────────────────────────────┘
```

- **Nothing saved:** a short line, the spoken language (automatic by default) and a Transcribe button. Nothing starts by itself (owner approved).
- **Saved text:** shown at once.
- **While it works:** phrases appear as they are recognised, starting near the playback position, then the rest of the file. Progress and Stop are in the footer.
- **Current phrase:** highlighted and kept in view. Scrolling by hand pauses the following; it resumes when a phrase is clicked, or 5 seconds after the last scroll.
- **Stopped before the end:** the text stays, the panel says how far it got and the button becomes Continue. It starts again from the playback position and skips what is done. A partial text found on opening a file looks the same.
- **Click on a phrase:** playback jumps to its start.
- **Dashes** that Whisper writes for a change of voice are kept as they come. Nothing depends on them.

### First use: download

- Owner: the first time, the same notice as for subtitles says that the model will be downloaded, with names, sizes, total and folder. Nothing downloads without a yes. Refusing goes back to the empty panel.
- The same applies to the translation model, the first time a language is chosen.
- Models are shared with film subtitles: whatever is already on the PC is not downloaded again.
- The words fit audio: "To transcribe audio, Lanterna downloads on this PC: …". The subtitle notice keeps its words.

### Translation

- The user chooses the language (owner request): "Translate…" opens a menu of the languages the translation model supports, and choosing one translates into it. The choice is remembered for all files in its own setting; film subtitles do not read it. Until there is one, the checked language is the first preferred subtitle language, else the interface language.
- The button is there whenever there is text and no translation runs, also over a complete one. Another language replaces the lines of the one before; what is saved for it is shown without a second run.
- It can start while the transcription is still running, and follows it.
- Each translation is under its phrase, matched by time. A phrase that could not be translated shows only the original.
- Once there is a translation the button shows or hides it.
- The language of the audio is in the menu but off, and says why.
- Call: translation never starts by itself for audio. The automatic option remains for film subtitles.

### Copy and Save

- Copy puts the whole text on the clipboard, with translations when they are shown.
- Save opens the system dialog with `.txt` and `.srt`, named after the audio file. It is off while the transcription or a translation runs; it works on a stopped, partial text too.
- `.txt`: one phrase per line, no times, the translation on the next line when shown. `.srt`: the times, with the translation as a second line when shown.
- Call: nothing is written next to the audio file unless Save is used, so music folders stay clean.

### Other events

- **Next file:** the work stops, what was done is kept, and coming back continues from there.
- **Casting to the TV:** the work stops, as for subtitles. The text stays readable and clickable.
- **Errors:** the same reasons as today (network, disk, engine, no audio), said in the panel, with a Try again button.
- **Deleting the models** in the settings is refused while a transcription or translation uses them.
- **Settings:** the model choice, spoken language and translation model are shared. "Generated subtitles model" becomes "Speech recognition model".

## Split-word fix

- Today a long phrase can be cut inside a word: "ital" / "iana". It affects film subtitles too.
- Cause: whisper-server cuts at its own line limit without looking at words. Lanterna does not send `split_on_word` today; adding `split_on_word=true` to the request fixes it.
- Measured on 2026-12-24 with the pinned engine and the turbo model, four dialogue scenes of the owner's language course (7 minutes, Spanish): 2 cut words in 139 lines before, 0 in 137 after.
- With lines up to 400 characters as well, lines that do not end a sentence go from 10 of 139 to 2 of 131.
- New texts only. Subtitles already saved stay as they are.

## Order of work

1. Core: split `speech` and `subtitles`, with no change in behaviour. All three apps still build and pass their tests. It lands alone.
2. Split-word fix.
3. Core: `transcript` with its tests.
4. Windows: window height, panel, save dialog, accessibility.
5. macOS and Linux, the same.
6. Translated strings in the 10 languages, agent cards, parity matrix, specs, user checks.

## Constraints

- Starts after 1.0.0 is out, on a new branch.
- `AGENTS.md` rules: cards updated in the same change, each file covered by one card, parity between the apps.
- Recognition and translation never contact anything but the local servers. Only confirmed downloads use the network.
- No Save dialog exists in any of the three apps today: it is new on each.
- From this Windows PC the core and the Windows app can be built and tried. macOS and Linux need CI and a check on real machines.

## Checks

- The existing speech and subtitle tests pass unchanged after step 1, apart from import paths.
- A test keeps `speech` free of imports from the player and the features.
- State machine: refuse the download, stop and resume, change file while working, cast while working, translate before the text is complete, lines redone after the language settles.
- Panel model: wrapped rows of different heights, current phrase, following paused by scrolling, narrow window, 200% scale.
- By hand on Windows: an interview with several voices, a song, a file with no speech, a file of over an hour, the window near the lower edge of the screen.

## Left to the builder

- Names of types and functions, how files are split, how the height is stored, icon and exact measures within the theme.
- How the entry point wraps the existing workers, as long as the rule on imports holds.
