# Checks requiring the user

Things Claude cannot do alone: listen, use physical devices, or test the screen reader's voice. Check them off here when done; successful tests should then be recorded in the plan.

## Casting to TV (3.L)

- [ ] Convert with an NVIDIA graphics card (NVENC) and send in 4K when the video needs conversion: the test PC has an AMD card.
- [ ] Google Cast (3.N): requires a Google device (Chromecast with Google TV or similar).

## Interface (3.O)

- [ ] Screen reader on the confirmation window (test: `lanterna.exe --debug-ask` from a debug build): does it read the message and both buttons?
- [ ] Screen reader on the F1 panel: does it read the title, the rows ("Ctrl+O: Apri file") and the Close button?
- [ ] On Windows, explicitly open an Insta360 LRV from Explorer, the picker, a drop, Recent files and Continue watching. With both lens files or a two-track original beside it, verify each button loads the chosen version. Remove one file of a split pair and verify the preview opens directly. Verify slow-playback fallback, playlist navigation and automatic startup restore never ask.

## Common features (3.P)

- [ ] Clearer dialogue: listen to a real movie with stereo output and a 5.1 track; the selected filter needs to be confirmed or adjusted.
- [ ] Audio delay with Bluetooth headphones or speakers.
- [ ] HDMI audio output selected from the Device menu.

## Release 0.5.0

- [ ] Automatic update from 0.4.0 to 0.5.0 on the installed Lanterna: within a day, open and close it, then check in Settings or the About panel that the version is 0.5.0.

## Release 0.6.0

- [ ] Automatic update from 0.5.0 to 0.6.0 (as for 0.5.0).
- [ ] A video shot vertically on a phone opens in a vertical window; a DVD or interlaced TV recording shows no "a pettine" lines in moving scenes.

## Generated and translated subtitles (3.R)

- [ ] Generate subtitles for two or three real movies (one in Italian, one in English, one with lots of music or noise): check that the sentences make sense, are in time, and that no invented sentences appear during music-only sections.
- [ ] Translate a movie's English subtitles into Italian: check that the local translation is acceptable as a "traduzione approssimativa".
- [ ] Start casting to the TV while subtitles are being generated: generation must stop.
- [ ] Cast an MKV with styled ASS subtitles (anime or colored signs) to the TV, turn on Subtitles ▸ "Mantieni lo stile dei sottotitoli": the style must appear on the TV.

## Automatic subtitle translation (3.U)

- [ ] Set Italian as the preferred subtitle language, set Subtitles to «Sempre» and leave automatic translation off. Open a real movie with only embedded English subtitles and check that Lanterna offers to translate them into Italian. Open a movie with Italian subtitles and check that the prompt does not appear.
- [ ] On another English-language movie, generate subtitles from the menu. The prompt must appear when Lanterna recognizes English. With automatic translation already on and the engine ready, translation must start automatically.
- [ ] Answer «No», then reopen the same movie without closing Lanterna. The prompt must not return. On another movie, check «Non chiedere più» and answer «No». Reopen Lanterna and try another English-language movie. The prompt must remain hidden and manual translation must be available.
- [ ] With a profile where the prompt is still enabled and the engine is not configured, answer «Sì, traduci» and cancel setup. Check in Settings that automatic translation is off again.
- [ ] Complete setup and let automatic translation start. While waiting, the indicator must be visible and the original subtitles must not be visible. As soon as the first Italian lines arrive, check that they are visible. Seek forward to a point that has not yet been translated and check that the indicator reappears until the translation arrives.
- [ ] Reopen a movie with a saved translation. With the option on, the translated track must be selected and visible immediately. With the option off, it must appear in the track menu without being selected automatically. During translation, manually select another track and check that Lanterna respects the choice.

## Translation models (3.V)

- [ ] Settings ▸ Subtitles: the following appear in this order: "Modello dei sottotitoli generati", "Scheda grafica" (card name and memory, or "Nessuna scheda grafica per l'IA: la traduzione usa il processore"), "Modello di traduzione" (Automatico / Leggero / Accurato) and "Traduci automaticamente i sottotitoli". There are no longer any rows about online services, keys or credit.
- [ ] On a PC with a dedicated 8 GB graphics card: "Accurato" can be selected and the row warns that it may slow down while subtitles are being generated; with "Automatico" Lanterna uses the Leggero model.
- [ ] On a PC with integrated graphics or no graphics card: the "Scheda grafica" row says that translation uses the processor; "Accurato" is dimmed, cannot be selected and the row gives the reason (a card with 7.5 GB is required); "Accurato" for the generated subtitle model is dimmed if there is no card or it has less than 2 GB.
- [ ] On a laptop with two graphics cards (integrated and dedicated): the reported card is the dedicated one; during translation and subtitle generation, Task Manager shows the load on the same dedicated card and not on the integrated one.
- [ ] Translation on the processor (PC without a dedicated graphics card, or with the dedicated card disabled): after the Leggero model downloads, the "Controllo del processore" row appears with the result (for example "11 s per 10 righe: OK") and the "Ripeti" button; the test takes at most about twenty seconds and does not repeat on every startup.
- [ ] On a PC that is too slow for translation on the processor: after the test (more than 20 s for 10 lines), the prompt "Elimina il modello" / "Tieni" appears, with "Elimina il modello" already selected; automatic translation remains off and the check row shows "troppo lento". If the processor does not have AVX2 or has fewer than 4 logical processors or 4 GB of RAM, no download starts and the message says which requirement is missing.
- [ ] Translate a movie's English subtitles into Italian with the selected model: the translation makes sense and is in time. Try once with the external network disconnected (models already downloaded): new lines are still translated.
- [ ] On the first startup after the update, on a PC where an online translation key was previously saved: the key is no longer in Windows ▸ Credential Manager ▸ Windows Credentials ("Lanterna/translation…" entries). If the old translation model (Gemma) was present, it disappears only after the new one has been downloaded and verified, and the download confirmation says so.

## Release 0.7.0

- [ ] Automatic update from 0.6.0 to 0.7.0 (as for previous versions).

## Release 0.7.1

- [ ] Automatic update from 0.7.0 to 0.7.1 (as for previous versions).
- [ ] "Controlla ora" button in Settings ▸ Updates: with an older version installed, it finds and downloads the new one and installs it when Lanterna closes, even with automatic updates off.
- [ ] After updating from 0.4.0, a DVD or TV recording (for example a VOB file) no longer shows "a pettine" lines in moving scenes.

## Release 0.8.1

- [ ] Automatic update from 0.8.0 to 0.8.1 on Windows, and `flatpak update` on Linux finds 0.8.1 from the repository.
- [ ] A 16:9 DVD-style video (720x576, non-square pixels) opens in a 16:9 window on the three systems.

## Release 0.8.0

- [ ] Automatic update from 0.7.1 to 0.8.0 on Windows (as for previous versions).
- [ ] Linux: `flatpak install --user https://lanternaplayer.com/flatpak/lanterna-player.flatpakref` installs without a signature warning, and `flatpak update` later finds new versions.

## Items still open in the plan that depend on you

- [ ] Taskbar (phase 3, Windows): check the button icons in the preview and the progress on the Lanterna button. The taskbar is hidden on this PC; the ready-to-use script is `windows/tools/check-taskbar.ps1`.
- [ ] Code signing certificate: purchase it, then sign the installer and program for the first public release.
- [ ] Phase 4 (macOS) and UniFFI bindings for Swift: a Mac is needed to build and test.
