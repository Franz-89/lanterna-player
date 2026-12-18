# Automatic subtitle translation — design

Date: 2026-12-18. Status: approved behaviour, awaiting the plan.

## Intent

Watching a film in a foreign language should need no clicks. When the subtitles on screen are in a
language other than the user's, Lanterna translates them with AI and shows the translation, keeping
the original as a track the user can pick later. Users who do not want AI (no plan, no interest) can
say so once and never be asked again.

Today everything below the trigger already exists (`windows/src/app/translate_ui.rs`,
`windows/src/speech/translate.rs`): translating generated subtitles while they grow, translating
embedded and external tracks, caching every translation on disk (`%LOCALAPPDATA%\Lanterna\subtitles`),
adding a "<Language> (translated)" track. What is missing is the decision to start, the question
that asks for it, hiding the original while the translation is on its way, and the indicator.

## Goals

- An opt-in option "Translate subtitles automatically" (setting, off by default).
- A one-time-per-file question that offers to turn it on when it would help, with "don't ask again".
- With the option on, translation starts by itself and the translated track becomes the one shown.
- No subtitles in the wrong language on screen while the user waits; a small indicator instead.
- Cached translations are shown at once on the next playback.

## Non-goals

- Starting the subtitle *generation* (whisper) automatically. It stays a manual menu action; the
  automation reacts to generated subtitles once they exist (cached or in progress).
- Translating picture subtitles (PGS, VobSub, DVB): they have no text.
- Guessing the language of a track that does not declare one.
- Changing the translation engines, the cache format or the target-language rule.

## Anti-goals (failure even if it works)

- Any dialog, download or setup window that appears without the user having said yes to automatic
  translation, or to the question.
- Nagging: asking again for the same file after "No", or ever again after "Don't ask again".
- Showing the original-language subtitles while the user believes a translation is coming.
- Overriding a track the user picked by hand, or persisting a choice Lanterna made on its own as if
  it were the user's (the per-file remembered subtitle track must not change because of the hiding).

## Definitions

- **Target language**: `App::translation_target()` — the first preferred subtitle language from the
  settings, else the interface language. Unchanged.
- **Source track**: the subtitle track currently selected, i.e. shown. Its language is: whisper's
  detected or forced language for the generated track (`speech_language()`), the track's `lang` tag
  otherwise. A track whose language is unknown is not a source.
- **Engine ready**: Local engine → `missing_translation_components()` is empty. Online engine →
  `online_form()` is usable and, for a non-local address, its notice was accepted
  (`settings.translation_notice`).
- **Translation needed** for the loaded file, all of:
  1. a subtitle track is selected (subtitles are on) and it is a text track with a known language;
  2. that language is not the target language (`lang::is_same_language`);
  3. no subtitle track of the file is already in the target language (embedded, external, generated,
     or a translated track already added);
  4. not casting to a TV, local file (same conditions translation has today).

## Behaviour

### When the option is off: the question

When "translation needed" becomes true for a file (after the file loads and the tracks are known, or
later when the generated track appears and its language is detected), and the user has not chosen
"don't ask again", and the user has not answered "No" for this file in this session, Lanterna asks:

```
Translate the subtitles?
The subtitles of this video are in English. Lanterna can translate them
into Italian with AI while you watch, and do it by itself for the next
videos too. You can change this in the settings.

[ Yes, translate ]   [ No ]
[ ] Don't ask again
```

- **No**: nothing happens; not asked again for this file until the app restarts. With "Don't ask
  again" ticked, the question is never shown again (persisted setting). Manual translation from the
  menu stays available.
- **Yes**: the option is turned on and saved, then the translation starts for this file as in
  "When the option is on". If the engine is not ready, the existing setup runs: the online service
  dialog (`translation_setup`) for the online engine, the model download confirmation (size and model
  terms) for the local engine. If the user cancels it, declines it, or the download fails, the
  option is turned off again and saved. The "Don't ask again" box is ignored on Yes.
- The question is asked at most once at a time and never while another of Lanterna's dialogs is open.
  Playback is not paused by Lanterna.

### When the option is on

- When "translation needed" becomes true and the engine is ready, the translation starts by itself
  for the selected source track (the same path as the menu's Translate entry: generated text is
  followed as it grows, other tracks are read once).
- If the engine is not ready (e.g. the model was deleted), nothing starts by itself and no dialog
  appears; the menu entry works as today.
- Online services: the translation of a whole film consumes the service's credit. The option's
  description in the settings says so.

### Hiding the original while waiting (approach A)

- From the moment an automatic translation starts until its first translated lines are added as a
  track, subtitle rendering is hidden (mpv `sub-visibility` off). The selected track does not change,
  so nothing is saved as the user's choice.
- When the translated track is added, it is selected and rendering is shown again.
- If the user selects a subtitle track by hand (or turns subtitles off/on) while waiting, that is the
  user's choice: rendering is shown again at once and the automatic selection of the translated track
  is dropped for this file (the translation itself keeps running; its track is added unselected).
- If the translation fails or is stopped, rendering is shown again.
- Manual translation from the menu keeps today's behaviour (no hiding).

### The indicator

- A small pill in the same glass style as the OSD, with a spinning ring and the text
  "Translating subtitles…". It is shown while an automatic translation is running and the playback
  position is not yet covered by the translated text: at the start, and after seeking into a part not
  yet translated. It disappears as soon as the current position is covered, when the translation ends,
  fails or is stopped, and when the user takes over (manual track choice).
- Placement (builder's call, decided by looking at it): bottom centre, just above where subtitles are
  drawn and above the controls bar when it is visible — where the user is looking for the subtitles.
  It must not collide with the 360° compass (top right) or the OSD message line (top centre).
- It never takes input; it does not appear in Picture-in-Picture if that looks cramped (builder's call).

### Respect for the user's choices on this file

Once the user stops the automatic translation, or picks a subtitle track by hand after it started,
Lanterna does not start or reselect anything by itself again for this file until it is loaded again.

### Cached translations

- On file load, if a translation of the selected source track into the target language exists in the
  cache, it is added as a track at once, also with the option off. It is selected only with the option
  on (and then the translation resumes only for what is missing).
- This covers generated sources (cache tag from the generated entry's key) and embedded/external
  sources (tag `e<ff_index>` / file tag), the same tags `translate_ui.rs` uses today.

### Settings

- New toggle in the subtitles / translation section: "Translate subtitles automatically", with a
  one-line description that mentions online credit use. Turning it on from the settings runs the same
  setup as "Yes" when the engine is not ready, and turns itself off again if the setup is not
  completed. Turning it off stops nothing that runs, but no new automatic start happens.
- New persisted flag for "Don't ask again" (no UI of its own beyond the question; turning the option on
  makes the question irrelevant). Builder may reset it when the user turns the option on and off again
  from the settings, if that reads naturally.
- New strings go through the project's i18n files for all ten languages (`windows-kit/i18n/*.toml`),
  translated by Codex per the user's rules.

## Approaches considered (for hiding the original)

- **A. Keep the original selected but hide rendering until the translation arrives** — chosen. Touches
  neither the per-file remembered track nor the subtitle-mode logic; the only flaw (the menu still
  shows the original as selected while waiting) is explained by the indicator.
- B. Turn subtitles off until the translation arrives. Rejected: Lanterna remembers the subtitle track
  per file and decides by subtitle mode; turning them off behind the user's back risks saving "off" as
  their choice and blurs user choices with automatic ones.
- C. Add and select an empty translated track at once. Rejected: mpv does not load an empty subtitle
  file; it would need a fake invisible cue, which is fragile.

## Constraints

- Window-thread code stays quick; all work runs on the existing worker threads and talks through events.
- No change to the cache format; existing caches keep working.
- Must work with the generated track appearing late (language known only after the first chunk with
  speech) and with tracks changing (audio track switch cancels generation today).
- Tests: the decision logic ("translation needed", when to ask, when to reselect) lives in pure
  functions with unit tests (as `speech/logic.rs` does today). UI checks follow the project's rule:
  post messages to the window and capture it, no synthetic global input.

## Calls made after the builder check

These were settled by the designer, not by the user; they can be revisited.

- **Engine ready includes the GPU.** The local engine needs a discrete GPU (`speech/translate.rs:146`).
  "Engine ready" for Local therefore also requires `gpu::detect() == Gpu::Discrete`, checked off the
  window thread (cached once per session). The automatic start uses its own silent readiness check and
  never goes through `translate_launch`'s setup branch.
- **Yes on a PC without a discrete GPU** (local engine selected): the online service setup opens
  instead of the no-GPU message, since local translation cannot work there. Completing it switches the
  engine to Online; cancelling turns the option off again.
- **The Yes flow carries a marker.** A run or setup started by Yes (or by turning the option on in the
  settings) is flagged; `Declined`, `Cancelled` and a failed download for a flagged run, or a cancelled
  flagged online setup, turn the option off and save it. Runs started from the menu are unaffected.
- **Hiding and "user takes over".** Lanterna gets a `sub-visibility` setter on the player. Visibility
  is reset to shown on every file load and whenever the automatic wait ends. A subtitle selection
  counts as the user's when it does not come from Lanterna's own `swap_track` selections (track the
  ids Lanterna itself selects and ignore the matching change); every entry point (menu, shortcuts, bar)
  counts the same.
- **Automatic selections are not remembered as the user's.** Selecting the translated track
  automatically must not write `FilePrefs.subtitle_track`; with the option on, the next load selects
  it again anyway. A translated track the user picks by hand is remembered as today.
- **Cached translations at load.** For embedded/external sources the lookup runs after load, once
  the selected track is known. For generated sources it runs when the generated track appears (cached
  or from a run). A translated track added this way counts as "a track in the target language" for
  condition 3, so the question is not asked when a translation is already there.
- **The indicator is per position.** The translate worker sends the covered ranges of its cache entry
  with each progress step (both source kinds write `covered` in the cache); the window shows the
  indicator when the position is outside them.
- **Unknown languages.** Missing tags, empty tags and `und`, `mis`, `mul`, `zxx` count as unknown.
- **The question waits its turn.** It is not shown while the translation setup dialog, the settings
  panel, or a worker's dialog is open; it is retried at the next state change, still once per file.

## Left to the builder

- Exact module split and event names; where the "asked for this file" and "user took over" state lives.
- The indicator's exact position, size, spinner drawing and fade, after looking at it in the app.
- Whether the confirm dialog (`crate::confirm`) gets a checkbox or a third button for "Don't ask again".
- How "position covered by the translated text" reaches the window (a new event from the translate
  worker, or the progress events already sent).
