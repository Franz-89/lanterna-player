# Checks requiring the user

Things Claude cannot do alone: listen, use physical devices, or test the screen reader's voice. Check them off here when done; successful tests should then be recorded in the plan.

## Transcript of an audio file

Open an audio file with speech and press **Transcript** in the bar. Windows was tried on one PC with models already there and a stand-in model for the translation. On 2026-12-26 the Linux app was tried in a virtual machine with GNOME on Wayland, and the macOS app in the background on an isolated copy, both with the real models.

### Not tried by anyone yet

- [x] First use on a clean computer: the question names the engine, the model, their sizes and the folder; No downloads nothing; Yes shows the percentage, then the transcript starts. A film afterwards asks nothing. Cut the network during a download: the message is understandable and trying again works. (tried on Linux on 2026-12-26, with the network cut during a download; on macOS the downloads)
- [ ] Translation with the real model (Hy-MT3): read the download question, then check that the text is good, and that every translation sits under its own line (for example an interview from 0:25 to 1:05, and a Korean or Japanese recording). No stray " /" at the end of lines. (done: Italian to English on Linux with the light model, English to Italian on macOS with the accurate one, every translation under its line; open: a long interview, Korean and Japanese)
- [ ] Listen to the text of a few recordings: no invented or repeated words, times that match. A song or an instrumental says no speech was found, or nearly so. (done: made-up voices in English and Italian; pure tones gave only "(Bell)" and "(soft music)"; open: real recordings)
- [ ] After a transcript translation, open a film with automatic translation on: it starts as usual. Stop a film translation from the menu.
- [ ] Narrator, VoiceOver and Orca read the lines, the message and the buttons, and say when a text or a translation is ready.
- [ ] Cast with the panel open: the current line follows the TV, Translate and the spoken language are off, and a run at work stops with its text kept.
- [ ] A real 200 % screen, and a move to a screen with another scale: the panel is sharp and nothing is cut.

### Windows

- [ ] With a recording of an hour or more, drag the window's width and the panel's lower edge by hand: smooth, and the list does not jump.
- [ ] Save over a read-only file, and copy while another program holds the clipboard: an error shows and the old file stays.
- [ ] Picture-in-picture and back with the panel open.

### macOS

- [ ] The Transcript button and menu entry show for audio files, not for video or pictures.
- [ ] Open the panel near the lower edge of the screen, and on a second screen left of or below the main one: the window stays on screen and on that screen. (not tried)
- [ ] Drag the lower edge: it stops at the minimum and at the screen; quit and reopen, the height comes back. Drag only the width: the height does not change.
- [ ] Full screen and back with the panel open; the next audio file keeps it; a video closes it. (done: the next file keeps it, a video closes it; open: full screen)
- [ ] On a long file, lines appear while it works, the current one is marked and followed, and scrolling by trackpad and wheel is smooth, without jumps while text arrives.
- [ ] A file with no speech says so. Press Transcribe with no model and open another file while the question is on screen: the question closes, the file loads and nothing starts. (open: a file with no speech)
- [ ] Translate, show and hide the translation, Stop, choose the spoken language; the translation language comes back after a restart. (done: Translate and what it shows; open: the rest)
- [ ] Film subtitles still generate and translate, also after a transcript and while one is at work.
- [ ] Copy; Save as plain text and SRT (the extension follows the pop-up, the folder is the audio's); saving where writing is not allowed shows an error and leaves the old file. (done: Copy, plain text in the folder of the audio; open: SRT and a folder that cannot be written)
- [ ] Tab from the bar into the panel and out, arrows, Page, Home, End, Space, Return, Esc; after a mouse click Space is pause again. (done: Tab, Shift+Tab, Esc back to the button, a click on a line; open: the other keys)
- [ ] Clicks and double clicks on the panel neither move the window nor go full screen; the wheel does not change the volume; a right click does nothing unexpected.
- [ ] Tooltips on buttons and on a cut message; change the interface language with the panel open.
- [ ] On an Intel Mac, the panel says that the speech components are not available, not that the file cannot be transcribed.

### Linux

Try X11 and Wayland, and the Flatpak besides a build outside it (only that build can translate).

- [x] The compact bar has the Transcript button for audio only. Opening grows the window downwards; closing gives back the small height, which cannot be changed by hand.
- [x] Resize the open window: the panel follows, and the height comes back after reopening and restarting.
- [ ] Wayland: tile the window with the panel open, also on a small screen: the panel takes what is left, nothing keeps resizing, and the tiled height is not remembered. (done at 1600 x 1000; GNOME gives the window back the size it had before the last full screen; open: a small screen)
- [x] Maximize and full screen with the panel open, then back: hidden in full screen, back afterwards.
- [ ] Start, Stop, Continue: the percentage shows, lines appear, the playing one is followed; a click on a line jumps there, also while casting. (done, casting apart)
- [ ] The spoken language and Translate menus open at their buttons; keys return to the window when they close; a new file closes them. (done, but for a new file closing them)
- [ ] Tooltips sit above the buttons; the message has one only when it is cut. (done on the buttons; open: a cut message)
- [ ] Wheel and touchpad over the panel scroll it, not the volume; a press or double click on it does not move the window, pause or go full screen. (done: the wheel; open: a touchpad)
- [ ] Tab from the bar into the panel and out, arrows, Page, Home, End, Enter, Space, Esc; Left and Right seek; Esc returns to the Transcript button. (done: Tab, End, Enter, Esc back to the button; open: the other keys)
- [ ] Copy; save as `.txt` and `.srt`. In the Flatpak the file appears where chosen, also when it replaces a longer one. (done outside the Flatpak: both formats, over a longer file, and a folder that cannot be written keeps the old file. The file dialog of GNOME 51 crashes by itself when the name offered exists already)
- [x] Flatpak: choosing a translation says why it cannot, and downloads nothing.
- [x] Film subtitles as before; open an audio file after a video and a video after an audio file while a run is at work.
- [ ] Change the interface language with the panel open; open Settings over it. (done: Settings)

## Start here: macOS and Linux level with Windows

The checks for the features macOS and Linux got last, and for the fixes made on all three apps with them. The boxes to tick are in the linked sections.

1. **Windows**: next episode in picture-in-picture, and the sleep countdown cancelled by opening another file: [Series](#series-skip-next-episode-sleep-timer-3v).
2. **Phone remote** with a real phone on the Wi-Fi: [Phone remote control](#phone-remote-control).
3. **Real TV**: pause, stop, cast again: [Casting to TV](#casting-to-tv-3l).
4. **Real receiver** with passthrough on: [all apps](#addresses-passthrough-statistics-and-speed), [macOS](#macos-addresses-passthrough-statistics-and-speed), [Linux](#linux-addresses-passthrough-and-statistics). The same sections hold web addresses and statistics.
5. **Series** (skip, mark the intro on a real series, next episode, sleep timer): [macOS](#series-on-macos-skip-next-episode-sleep-timer), [Linux](#linux-series-next-episode-and-sleep-timer).
6. **macOS**: keyboard context menu, long notices and the Insta360 question: [Addresses, passthrough, statistics and speed](#addresses-passthrough-statistics-and-speed).
7. **Windows and Linux**: the Insta360 question: [Interface](#interface-3o).
8. **macOS and Linux**: the last fixes that level them with Windows: [Level with Windows after 1.0.0](#level-with-windows-after-100).

## File conversion (Windows)

Tried in a release build driven by UI Automation and posted messages, without a real mouse or keyboard; the open lines are what is left. Also tried: the panel opened from the start screen and from the right-click menu over a video, in English and Italian, scrolled in a small window and closed with Esc; a batch cancelled; the question when closing during a batch; the notice at the end with the panel closed; new MP3, JPG and AVIF files reopened in Lanterna.

- [ ] Start screen, "Convert…": add a few songs with "Add files" and with "Add a folder", convert to WAV into a chosen folder, then "Show in folder": Explorer opens with the first new file selected. (done: songs to MP3 into a chosen folder; open: WAV, "Show in folder", the system pickers by hand)
- [ ] Drag files from Explorer over the panel: the pointer says they can be dropped, and during a batch, or with only subtitles or 3D models, that they cannot; the picture of the dragged files is shown. A file of an unknown kind (`.txt`) keeps the "copy" pointer, as it could be a folder, and dropping it does nothing.
- [ ] While a long batch runs, play a film: no stutter. Lock the screen or wait: the PC does not sleep until the batch ends. (done: a film kept playing during a batch of photos; open: stutter judged by eye, sleep)
- [ ] While 500 photos are converted to JPG, and then 100 to AVIF, use a browser (scroll long pages, play a video in it): it answers as usual.
- [x] A file that fails: add two songs, delete one in Explorer, press "Convert". The other one is converted, the deleted one is listed as failed with its reason.
- [ ] Add songs from a USB stick and pull it out during a long batch: those files fail with a reason, the others go on, and no half-written file is left that looks finished.
- [ ] A release build started from Explorer: no console window flashes during a batch, and it takes about as long as `convert_bench` measures (see `docs/agent/features/file-conversion.md`).
- [ ] With the interface in Spanish, Brazilian Portuguese or Russian: the three quality buttons show whole words.
- [ ] Videos: convert a phone clip to MP4 (the panel says it is without loss), MKV, WebM, GIF, and an HDR clip to MP4 (still HDR on an HDR screen) and to GIF (as bright as in the player). (done: MP4 without loss, an AVI to MP4, WebM, GIF, an HDR clip to MP4 at Small and to GIF, reopened in Lanterna; open: a phone clip, MKV, HDR and brightness on an HDR screen)
- [ ] 360 camera files: add a folder with a recording of an Insta360 (both `.insv` files and its `LRV_`) and an `.insp`. The recording is one entry. Convert to MP4 and JPG, then open the new files in Lanterna: they open in the 360 view, with a level horizon and no step where the two lenses meet, and the video has its sound in time.
- [ ] Narrator or NVDA: every choice, the progress and the list of failed files are spoken.
- [ ] Shut Windows down during a batch: it does not wait, and no half-written file is left that looks finished.

## File conversion (Linux)

Tried on 2026-12-26 in a virtual machine with GNOME on Wayland; the open lines are what is left.

- [ ] Start screen, "Convert…" (mouse, then Tab and Enter): the panel opens, looks like the Windows one in a wide, a short and a narrow window, and closing it with Esc gives the focus back to the button. Space still pauses the film while no control has the focus; holding Enter or Space acts once.
- [ ] Add songs with "Add files" and "Add a folder", convert to WAV beside them and into a chosen folder, then "Show in folder": the file manager opens with the first new file selected. (done: folders of songs, pictures and episodes, a film to MP4 and WebM, "Show in folder"; open: "Add files", WAV)
- [ ] Drag files over the panel (added, or refused by the pointer during a batch and for subtitles only) and over the film (opened).
- [ ] During a long batch: the PC does not suspend; with the panel closed a notice appears at the end; closing the window asks, "No" keeps the batch and "Yes" closes leaving no half-written file. (done: the notice, "No", and GNOME is asked not to suspend; open: "Yes")
- [x] A file that fails: add two songs, delete one in the file manager, press Convert. The other one is converted, the deleted one is listed as failed with its reason.
- [ ] Orca: every choice, the progress bar and the list of failed files are spoken.
- [ ] Log out during a batch: the session does not hang on Lanterna, and no half-written file is left that looks finished. (done: SIGTERM leaves nothing behind; open: a real log out)
- [ ] Flatpak: add files with the picker and by drag, press Convert with "beside the originals": it asks for a folder; choose one and check the new files are there on the host. Repeat with a chosen folder kept from an earlier start. (done: "beside the originals" asks for a folder, a chosen one gets the files, also after a restart; open: files by picker and by drag)

## Command line (Windows)

With the player installed by Setup.

- [ ] In a new PowerShell and a new Command Prompt, `lanterna --version` answers; a terminal opened before the installation does not know it. After uninstalling, a new terminal does not know it either.
- [ ] In a folder of HEIC photos, `lanterna convert *.heic --to jpg` converts them all, in both terminals; names with accents or Japanese letters stay intact, also with `> list.txt` in the Command Prompt, and in PowerShell once `[Console]::OutputEncoding` is UTF-8, as the site page says.
- [x] Ctrl+C in a long `lanterna convert`: it stops with exit code 130, no half-written file is left and no `ffmpeg.exe` stays.
- [x] `lanterna film.mkv` with Lanterna closed opens it; with Lanterna open the running one takes the file and comes to the front.
- [ ] With no speech or translation model, `lanterna transcribe film.mp4 --translate it`: one question for everything, both downloads after "y", then only the translated file.
- [ ] `lanterna subtitles` on a video with the real model: it asks before downloading, writes the file, and the computer does not sleep meanwhile.
- [ ] While a command works, an automatic update of the player waits.

## Command line (Linux)

With the Flatpak installed.

- [ ] `flatpak run io.github.franz_89.lanterna-player info <video>` answers over ssh too, with no window.
- [ ] `convert` beside a file outside `Pictures/Lanterna` is refused with one message; the `flatpak override` line it prints, run as written, makes the same command work.
- [ ] With the alias of the website in `~/.bashrc`, `lanterna convert` works in a new terminal; `--out ~/Pictures/Lanterna` needs no permission.
- [ ] `lanterna transcribe` with the real model: it asks before downloading and writes the text file; the computer does not suspend meanwhile (on the desktop, not over ssh).

## Command line (macOS)

With the app copied to Applications.

- [ ] Lanterna ▸ "Install the Command Line Tool…": the password is asked if `/usr/local/bin` needs it, a message says the tool is installed, and `lanterna --version` works in a new Terminal. Choosing it again says it is installed; Cancel on the password shows nothing.
- [ ] With another file called `/usr/local/bin/lanterna` there, the menu says so and leaves it as it is.
- [ ] On Apple Silicon, `lanterna transcribe` with the real model writes the text file; on an Intel Mac it says there is no engine.
- [ ] Run a long `lanterna convert`: no Dock icon, no window, nothing in ⌘Tab. The app can be opened and used while it runs.
- [ ] `lanterna film.mkv` with Lanterna closed opens it; with Lanterna open the running one takes the file and comes to the front. The same with an `https://` address.
- [ ] Open Lanterna straight from the DMG and choose the menu item: it asks to move the app to Applications.
- [ ] Move the app elsewhere and run `lanterna --version`: the message says to install the tool again.

## File conversion (macOS)

Tried on 2026-12-26 in the background, on an isolated copy; the open lines are what is left.

- [ ] "Convert…" from the start screen, the File menu and the right-click menu: the panel looks like the Windows one in a wide, a short and a narrow window, scrolls with the trackpad and closes with Esc and with a click outside. Space pauses the film while no control shows the focus; Tab walks the controls; holding Return or Space acts once. (done: from the File menu, in a wide, a short and a narrow window, scrolling, Esc)
- [ ] Add songs with "Add files" and "Add a folder" (it starts beside the open file), convert beside them and into a chosen folder, then "Show in folder": Finder opens with the first new file selected. (done: a film to M4A and a HEIC photo to JPG beside them)
- [ ] Drag files over the panel (added, or refused by the pointer during a batch and for subtitles only) and over the picture (opened).
- [ ] A file that fails: add two songs, delete one in the Finder, press Convert. The other one is converted, the deleted one is listed as failed with its reason.
- [ ] Convert beside files in Desktop, Documents, Downloads and on an external disk: macOS may ask for access; after "Don't Allow" the panel asks for a folder and no half-written file is left.
- [ ] The same question left open for more than 5 s and then allowed: the batch goes on, or the panel asks for a folder and choosing to save beside the originals again then works. `tccutil reset All io.github.franz-89.lanterna` makes macOS ask again.
- [ ] During a long batch: the Mac does not sleep by itself; with the panel closed a notice appears at the end; closing the window and ⌘Q ask, "No" keeps the batch and "Yes" leaves no half-written file, also from Picture-in-Picture and with the window minimised.
- [ ] Log out during a batch, also with the question about quitting on screen or unsaved changes in the photo editor: the batch does not hold the log out, and no half-written file is left.
- [ ] With "Keyboard navigation" on (System Settings → Keyboard): Tab still walks the panel's controls with one focus ring, and Return and Space press the focused one once.
- [ ] Press "Add files", "Add a folder" or the folder button again while a picker is open: no second picker appears.
- [ ] VoiceOver: every choice, the progress bar and the list of failed files are spoken, and the progress does not flood; after closing a panel opened from the start screen the cursor is back on "Convert…".

## Casting to TV (3.L)

- [ ] On Windows, macOS and Linux, cast a video to a real TV, press pause and right after it stop casting: the TV stops, it does not go on playing or stay on the paused picture. Cast to the same TV again at once: the new cast starts (it may wait a few seconds for the first one to close) and shows no error.
- [ ] Convert with an NVIDIA graphics card (NVENC) and send in 4K when the video needs conversion: the test PC has an AMD card.
- [ ] Cast a WebM and an MKV with WebVTT subtitles to a real TV with the subtitles on: the lines show on the TV.
- [ ] Google Cast (3.N): requires a Google device (Chromecast with Google TV or similar).

## Interface (3.O)

- [ ] Screen reader on the confirmation window (test: `lanterna.exe --debug-ask` from a debug build): does it read the message and both buttons?
- [ ] Screen reader on the F1 panel: does it read the title, the rows ("Ctrl+O: Apri file") and the Close button?
- [ ] On Windows and Linux, explicitly open an Insta360 LRV from the file manager, the picker, a drop, Recent files and Continue watching. With both lens files or a two-track original beside it, verify each button loads the chosen version. Remove one file of a split pair and verify the preview opens directly. Verify slow-playback fallback, playlist navigation and automatic startup restore never ask.
- [ ] On a 360 video on each platform, turn the mouse wheel (macOS: two-finger scroll): the view zooms between 25° and 120° and stops at both ends. Over the speaker button and the volume slider the wheel changes the volume, and Ctrl+wheel (⌘+scroll on macOS) zooms there too. On a flat video the wheel is still the volume.

## Phone remote control

- [ ] macOS: open a file with several audio and subtitle tracks and choose **Playback ▸ Phone remote control…**. The panel shows the QR code, link, code, "No phones connected" and Turn off; closing it leaves the menu item checked. Scan it from a phone on the same Wi-Fi (macOS may ask once for local network access and, with the firewall on, for incoming connections: allow). Check title and thumbnail, play/pause, seeking, volume, mute, previous/next, tracks, speed, full screen and the skip button on an episode with an intro. Connect two phones: both IPs show and one disappears when its tab closes. Turn off: the pages disconnect and the old link fails; turn it on again for a new code. Quit with a phone connected. With a TV casting, Turn off must leave the TV playing, and starting a cast with the remote on must not drop the phone.
- [ ] Open a playlist with multiple audio or subtitle tracks. On this PC, choose **Playback ▸ Phone remote control…**, accept the prompt, copy the link and open it in a browser. The same link also works with the address replaced by `127.0.0.1`, keeping the port and complete path. Confirm that local controls update the page and that the browser changes playback on the PC.
- [ ] On the same Wi-Fi, scan the QR code on Android Chrome and iPhone Safari. Test the title and thumbnail, play/pause, both 10-second jumps, drag and release on seek and volume, mute, previous/next, track selection, speed and PC full screen. Verify that intro, recap, credits and preview skips, and undo when offered, appear and disappear with the PC offer. Check command acknowledgement in the browser network inspector on the LAN against the 200 ms target.
- [ ] Connect two phones and verify both IPs appear in the panel. Close one tab and confirm it disappears. Check an incomplete or altered link gives no pairing information, **Turn off** disconnects both pages, and the old port is closed when TV casting is idle. Turn it back on and verify the old code fails. Repeat shutdown by closing Lanterna with a phone connected. With a TV casting, verify **Turn off** leaves the TV playing and the phone link stops working.
- [ ] Linux: choose **Playback ▸ Phone remote control…**: a question asks before anything listens. Cancel, Esc and closing the window leave no open port (`ss -ltn`); OK opens the panel; reopening the panel of a running session asks nothing. Behind an open dialog (address, sleep question) the phone's play/pause, seek, volume and mute still act and the rest does not; while the Insta360 full-resolution question is up no phone command acts.
- [ ] Linux: on a PC with a firewall zone that blocks incoming ports (firewalld `public`), check the phone cannot connect and that opening the port (or the home zone) fixes it; nothing prompts. Check the panel with Orca and the keyboard, QR legibility, link wrapping, and the Flatpak build listens (`--share=network`). Turn off, then close the window with a phone connected, and confirm the port is closed (`ss -ltn`).
- [ ] On a fresh Windows install or separate app copy, check the first-use firewall permission, the public-network warning, and cancellation before listening. Check the menu and panel with keyboard and Narrator, and inspect QR legibility, link wrapping, the stop button and scrolling at 1366×768 and 200% scaling. Repeat pairing after selecting another app language.

## Addresses, passthrough, statistics and speed

Use the network-enabled DLL set alongside the Windows executable. For a development test with a standalone network-enabled DLL, copy the player into a separate directory beside that DLL. Run with `--verbose` and an isolated `--profile-dir` to collect `lanterna.log` without using the installed profile.

- [ ] With the network-enabled Windows media bundle, open a real MP4 over HTTPS from Open ▸ Address… and paste a real HLS address with Ctrl+V from both the video and the empty window. Try a DASH address, a refused FTP link, a disconnected server and a 404. Verify a connection notice appears and a new address can be opened afterwards.
- [ ] Reopen the MP4 from recents after watching it past the resume threshold. Check it resumes and shows seek previews. Hover the seek bar and taskbar for a live or durationless stream and verify that neither shows video frames.
- [ ] On macOS with a real Insta360 recording (both lens files, or a two-track original) and its LRV beside it, open the LRV from Finder, the Dock, a drop, the open panel, Recent files and Continue watching. Verify a sheet of the window asks, "Play at full resolution" is the default, Esc keeps the preview, and each answer plays the chosen version once. Remove one lens file and verify the preview opens without asking. Open another file while the sheet is up: it must win, and the sheet must go.
- [ ] On macOS trigger the longest notice in German, Russian and Japanese (for example the Insta360 preview notice, or any error shown over a very narrow window): the text wraps onto up to three lines with an ellipsis after the third, over the bar and the title, in PiP and in a small window; VoiceOver announces all of it.
- [ ] On macOS press ⇧F10 (fn⇧F10 on a laptop), ⌃↩ and, with a PC keyboard, the Menu key: the context menu opens at the middle of the video, or by the control the Tab key put the focus on; the arrows reach the first entry; nothing opens in the address sheet's text field, with a sheet up or while another menu is open. Check the F1 panel row.
- [ ] Choose 1.5× for one file, advance within its playlist, and verify 1.5× carries. Open a new file from Explorer at 1×, then reopen the first file at 1.5×. Restart and confirm the same saved speed.
- [ ] Play AC-3 and another supported format with a compatible HDMI or S/PDIF receiver. Check the receiver identifies the bitstream and that the Audio menu, slider, volume keys and mute show the receiver volume message. Switch to PCM or turn passthrough off and check normal volume control.
- [ ] Open Statistics on real 4K HDR and Dolby Vision video and with hardware decoding disabled. Compare the reported decoder, HDR, codecs and frame counts with the media and output. Copy the full report into a plain-text editor. Check that closing the panel stops refreshes and reopening starts them again.
- [ ] With a test address containing dummy credentials, a query and a fragment, verify the Statistics panel and the copied report show only the scheme, host and path. Reopen from recents and verify it still uses the original address.
- [ ] Submit an address over 8 KiB from Open ▸ Address… and with Ctrl+V. Verify both routes show the invalid address notice. Close the dialog with Esc and confirm it can reopen.
- [ ] At high DPI, verify the dark address field with keyboard navigation, paste and Esc. Verify F1, the Statistics controls and screen-reader labels. Compare `--measure` startup timing with the preceding build.

## macOS: addresses, passthrough, statistics and speed

- [ ] Open a real MP4 over HTTPS from File ▸ Address… (⌘L) and paste a real address with ⌘V on the video and on the start screen. Check that ⌘V inside the sheet's field still pastes.
- [ ] Reopen it from recents after watching past the resume threshold and check it resumes. Check the address is not in the Dock or Finder recent documents.
- [ ] Open an address with dummy credentials and a query. Check the window title, recents, Statistics copy and Console log show no credentials or query.
- [ ] With a compatible HDMI receiver, play AC-3 with passthrough on. Check the volume bar, mute, Audio menu and keys are disabled with the notice, VoiceOver reads it, and normal audio has working volume again.
- [ ] Open Video ▸ Statistics (⌘I) on a real 4K HDR video: check the rows, that hardware decoding reads VideoToolbox, copy, Esc, scrolling in a small window and VoiceOver. Open another file with the panel open.
- [ ] Choose 1.5× for one file, advance within its playlist (it carries), reopen the file (it comes back at 1.5×), open a new file from Finder (it starts at 1×).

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

- [ ] On each app, open a video with sound and no subtitles: the subtitles button of the bar is not grey, and a click (or C) opens the small panel on its Subtitles page with "Generate subtitles…". Choose it: the generation starts as from the menu, the page shows "Stop generating subtitles" with the percentage (also while paused), and the subtitles appear. After that the button turns them off and on.
- [ ] The subtitles button is grey for a video without sound, a network address and while casting, when there are no subtitles; with subtitles it works as before.
- [ ] Generate subtitles for two or three real movies (one in Italian, one in English, one with lots of music or noise): check that the sentences make sense, are in time, and that no invented sentences appear during music-only sections.
- [ ] Translate a movie's English subtitles into Italian: check that the local translation is acceptable as a "traduzione approssimativa".
- [ ] Start casting to the TV while subtitles are being generated: generation must stop.
- [ ] Generate subtitles for a movie in a folder you can write to and let them finish: `<movie name>.<language>.srt` (for example `Film.it.srt`) appears next to the movie, and not before the generation is complete. Stop a second generation half way: no file appears. Do the same with a translation (the target language in the name). Reopen the movie: the track list shows the subtitles once, not twice. In Settings turn off "Save AI subtitles next to the video" (all three apps) and check that a new generation leaves no file. Put a different `Film.it.srt` there first and check that it is untouched and Lanterna writes `Film.it.ai.srt`. Make the folder read-only (or open a movie on a read-only share) and check that the generation still finishes with no error message.
- [ ] Cast an MKV with styled ASS subtitles (anime or colored signs) to the TV, turn on Subtitles ▸ Appearance ▸ "Mantieni lo stile dei sottotitoli" and check that the style appears on the TV.

## Dual subtitles and audio synchronization on Windows

- [ ] Open a video with two overlapping subtitle tracks. In Subtitles ▸ Second subtitle, select the other track. Check that the smaller line is above the primary and both lift when the bar appears. Change the second track's delay and position. Open another video, then reopen the first and check that all three choices return.
- [ ] Translate a track or use an existing translation. Select the translation, then toggle Second subtitle ▸ "Mostra anche l’originale". Check the original appears above it and the translation stays selected when the original is toggled off.
- [ ] Generate a speech sample with `python tools/make-subtitle-sync-sample.py`, or use a local video with speech and a deliberately late SRT. Open `samples/subtitle-sync.mov`, load `samples/speech-late.srt`, then choose Subtitles ▸ "Sincronizza con l’audio". Check the shift notice and listen for each cue to appear as its speech clip starts. Reopen the video, check the synchronized track returns, then choose "Annulla la sincronizzazione" and check the late timing returns.
- [ ] Start synchronization on a full-length film with embedded text subtitles. Check that the progress indicator appears immediately and updates during extraction and alignment. Reopen Subtitles and choose Cancel. Check the original is still selected. Try a mismatched subtitle and check that the refusal gives a reason and keeps the original selection.
- [ ] Synchronize an ASS or VTT track and check the result notice mentions style and position loss. Select a generated or translated track, reopen the video, and check that it stays primary. Promote a secondary track to primary and check that reopening leaves the secondary slot empty.
- [ ] Start a synchronization and press Cancel at the very end, when the percentage reaches 100: the original stays selected, or the synchronized track is selected and the Subtitles menu offers "Annulla la sincronizzazione" (Undo). Never a synchronized track with no Undo.
- [ ] Start a synchronization, then at once choose another subtitle or audio track, and start it again on the same file: the pill of the first run does not jump back to its own percentage, only the new run shows.
- [ ] Run the NAS regression with `LANTERNA_SYNC_MOVIES` pointing to the film folders and `LANTERNA_SYNC_SUBTITLES` pointing to the matching SRTs. Use `cargo test --release -p lanterna-core --test integration subtitle_sync_nas_films -- --ignored --nocapture`. Compare the printed offset, rate and run time for the original, shifted and drifted variants.

## Dual subtitles and audio synchronization on macOS

- [ ] Open a video with two subtitle tracks. In Subtitles ▸ Second subtitle (menu bar and right-click menu) select the other track, then do it again from the gear panel (Subtitles ▸ Second subtitle). Check the smaller line sits above the primary and both lift when the bar appears. Change the second track's delay and position, open another video, reopen the first and check all three come back. Press C: both lines go; press C again: both return.
- [ ] Check Subtitles ▸ Delay shows "Delay: +0 ms" and moves by 100 ms, Appearance holds size, background and (with a cast-capable build) keep style, and the order matches the Windows menu.
- [ ] Select a translation (or use an existing one) and toggle Second subtitle ▸ "Show the original too": the original appears and the translation stays selected.
- [ ] Open a video with speech and a late SRT (the Windows sample works), choose Subtitles ▸ "Synchronize with audio". The percentage appears in the pill above the subtitles at once and rises; the result notice names the shift. Reopen the video: the synchronized track returns. Choose Undo: the late timing returns. Cancel a run half way: the original stays selected. Change the audio track or open another file while it runs: nothing is applied and no notice appears. Try a mismatched subtitle: the refusal gives a reason.
- [ ] Quit the app while a synchronization runs: no `ffmpeg` process is left behind.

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

## Series: skip, next episode, sleep timer (3.V)

- [ ] Open `samples/series/Some Show - S01E01 - Pilot.mkv` (chapters "Previously on Lanterna", "Opening", "Part 1", "Ending"): the playlist panel (Ctrl+P) lists the three episodes as "S01E01 · Pilot", "S01E02 · Second", "S01E10 · Tenth", in that order, and Next goes E01, E02, E10.
- [ ] With «Salta intro e titoli» = «Chiedi»: at 0:00 the button «Salta riassunto» appears at the bottom right, also with the pointer still and the controls hidden. Click it: playback jumps to 0:03 where «Salta intro» appears; press X: it jumps to 0:08. Outside those chapters X says "Niente da saltare qui".
- [ ] With «Automatico»: «Salta riassunto» shows "Salto tra 3 s…", then skips and shows "Riassunto saltato" with «Annulla» for about 8 s; «Annulla» (or X) goes back to the chapter start. With «Mai»: no button appears, X still skips.
- [ ] Tab reaches each visible series button after the bar. Narrator announces the labels and can invoke them. Check that the Next episode tooltip and UIA HelpText name the episode. Mouse interaction leaves the keyboard ring hidden.
- [ ] Let E01 reach 0:18 (chapter ?Ending?). Only «Prossimo episodio» appears on the right as an amber primary button with a smooth fill from left to right. Pause freezes the fill. Click or Enter starts E02 immediately and letting the countdown finish starts it automatically. Check the same priority for previews and Automatic skip mode. Compare at narrow width and high DPI. The button follows the bar and hides while any modal overlay (gear, settings, playlist, shortcuts) is open.
- [ ] On E01 press Esc during the countdown, including in fullscreen and with keyboard focus. Check that «Prossimo episodio annullato» appears and «Salta i titoli» can return. Playback stops at EOF even with Repeat ▸ folder. Turn autoplay off or open an episode without a following one and check that the eligible end skip is the sole prompt.
- [ ] Menu ▸ Riproduzione ▸ «Timer di spegnimento» ▸ 15 minuti shows the remaining minutes in the entry; T cycles the values with an OSD each time. Action «Metti in pausa»: after the time the video pauses; during the last 10 s the sound fades and comes back at the old level when the timer is turned off. Close Lanterna during a fade and reopen it: the volume is the one you had before the fade.
- [ ] Open E01 (with E02 beside it, autoplay on) and enter picture-in-picture before the credits: no button appears, the file plays to its very end and E02 starts by itself with PiP still open. Repeat with Esc pressed in the normal window first, with autoplay off, with repeat file, with the end-of-file timer and on the last episode: playback stops at the end. Leave PiP in the credits: the normal countdown shows again; leave it at the end of the file: E02 starts once.
- [ ] With the suspend dialog open (30 s), open another file, or start a cast, or set the timer to Off with T: the dialog closes, «Timer annullato» shows and the PC does not go down. Check the volume comes back after a fade if you cast or close the file during the last 10 s.
- [ ] «Fine di questo file»: at the end of E01 playback stops (no next episode). «Fine della playlist»: E01, E02 and E10 play through and then stop.
- [ ] «Poi sospendi il PC» with a 15 min timer (or set the system date near, or test with the end of a short file): a dialog "Il PC andrà in sospensione tra 30 secondi" with «Annulla» (the default button) and «Esegui ora» appears with a countdown on the OSD. Enter, Space, «Annulla» or Esc: nothing happens and playback stays paused. Let it run out once to confirm the PC goes to sleep, then do the same with «Poi spegni il PC» (save your work first).
- [ ] Intro by sound: open `samples/series-intro/Intro Show - S01E01.mkv` (the opening is 4–24 s). Menu ▸ Riproduzione ▸ «Intro della serie»: «Segna la fine» is disabled. At 0:04 choose «Segna qui l'inizio dell'intro» ("L'intro inizia a 00:04…"), at 0:24 choose «Segna qui la fine dell'intro» ("Memorizzo l'intro…", then "Intro segnata. La cerco negli altri episodi…", then "Intro trovata in 2 episodi su 2"). Shift+X does the same in two presses. With `--verbose`, `lanterna.log` has the `intro:` lines.
- [ ] Open E02 (opening 12–32 s) and E03 (22–42 s): «Salta intro» appears over each opening and skips to its end; «Automatico» skips after 3 s with «Annulla»; «Mai» shows no button. A file with an intro chapter keeps the chapter's range.
- [ ] «Dimentica l'intro di questa serie» removes the button at once and in the other episodes; marking again (in any episode) replaces the mark. Closing and reopening Lanterna keeps the mark.
- [ ] With a real season (several episodes, no intro chapters, cold opens of different length): after marking one episode the message says in how many episodes the intro was found; the button starts within a second of the real start of each opening and ends at its end. Opening an episode with a different intro (a pilot) offers nothing.
- [ ] Settings ▸ Riproduzione shows «Salta intro e titoli» (Chiedi/Automatico/Mai) and «Prossimo episodio automatico»; the prompt labels and the episode tooltip are translated when the interface language changes.


## Series on macOS: skip, next episode, sleep timer

- [ ] Open `samples/series/Some Show - S01E01 - Pilot.mkv` on the Mac: the playlist shows "S01E01 · Pilot" style labels, the chapter buttons appear at the bottom left (intro, recap) or bottom right (credits, preview) above the bar, and X skips the chapter. With the bar hidden the button stays and the pointer can still press it.
- [ ] Settings ▸ "Skip intro and credits": Ask keeps the button, Automatic counts 3 s then skips and offers Undo for 8 s, Never shows nothing. Tab reaches the visible buttons after the bar controls, and VoiceOver reads their names and the countdown.
- [ ] At the credits the "Next episode" button fills over 10 s and starts the next file; Return plays it now, Esc cancels and the skip button comes back. Pausing, opening the gear or settings panel, or starting casting holds or clears it.
- [ ] Playback ▸ Sleep timer and T: 15 minutes shows the minutes left, the volume fades over the last 10 s and is restored afterwards (quit and reopen: the saved volume is the normal one). End of file and end of playlist stop at the right file.
- [ ] Sleep action "Sleep the Mac" and "Shut down the Mac": a sheet counts down 30 s with Cancel (default, also Esc) and "Do it now". Cancel keeps the Mac on. Letting it run out, or "Do it now", really sleeps or shuts down the Mac; macOS asks once to allow Lanterna to control System Events/the login window the first time. This was not exercised in the automated tests.
- [ ] On macOS, with the 30 s sheet of the sleep timer open, open another file from Finder or the Dock: the sheet closes, "Sleep timer cancelled" shows, the file plays and the Mac stays on.
- [ ] Mark the intro: open `samples/series-intro/Intro Show - S01E01.mkv` (the opening is 4–24 s). Playback ▸ Series intro: "Mark intro end here" and "Forget…" are greyed. At 0:04 choose "Mark intro start here" ("Intro starts at 0:04…"), at 0:24 "Mark intro end here (started at 0:04)": "Learning the intro...", "Intro marked. Looking for it in the other episodes...", then "Intro found in 2 of 2 other episodes". ⇧X does the same in two presses; the key also shows next to the start entry in the right-click menu.
- [ ] Open E02 (opening 12–32 s) and E03 (22–42 s): "Skip intro" appears over each opening and skips to its end; Automatic skips after 3 s with Undo; Never shows nothing. With the Mac in VoiceOver the three entries and the messages are read. Quit and reopen Lanterna: the mark is still there.
- [ ] "Forget the intro of this series" removes the button at once and in the other episodes; marking again in any episode replaces the mark. Start a mark in a long season and press Forget, change file to another folder, close the window or quit while "Looking for it…" is shown: the search stops (no `ffmpeg` left in Activity Monitor) and no message follows.
- [ ] Picture-in-picture: while a season episode plays, enter picture-in-picture before the credits. No button or countdown shows, the file plays to its end, then the next episode starts and picture-in-picture stays open. Cancel with Esc before entering: nothing starts at the end. On the last episode, or with "Next episode automatically" off, nothing starts. Leaving picture-in-picture after the credits began shows the countdown again.

## Control bar layout and shortcuts (3.AA, Windows)

- [ ] Single-row bar visuals at 100%, 150% and 200% DPI (1920×1080 and 1366×768): `60` DIP glass capsule pill with `Previous` (`36`, icon `20`) · `PlayPause` (`40`, icon `24`) · `Next` (`36`, icon `20`), `Mute`, `Elapsed`, centred flexible `Seek` (`≥ 96` DIP), `Total`, `Subtitles`, `Settings`, `Pip`, optional `Cast`, `Fullscreen`, all drawn with crisp Material Symbols Rounded paths (no square boxes or clipping) and `Previous`/`Next` dimmed when unavailable.
- [ ] Play to end of file: Play icon switches to `replay` and replays from the start when activated; pause/play and seek bar hover smoothly expand track (`4` → `6` DIP) and amber knob (`6` → `8` DIP).
- [ ] Hover preview with chapters: hover the seek bar in a chaptered video (both windowed and fullscreen, and at 200% DPI) and verify the thumbnail sits on top, the chapter name sits directly under it (one line with ellipsis, at most thumbnail width; meaningful titles as-is, generic/timestamp titles as `"Capitolo N"`), and the hovered time sits below the chapter name; verify thumbnail + time only without chapters, and chapter name + time in the small tooltip in audio mode or without a thumbnail.
- [ ] Speaker & collapsible volume: hover or Tab onto `Mute`/`Volume` slides `Elapsed` smoothly over ~150 ms to reveal the `64` DIP volume slider, and leaves smoothly ~400 ms after exit without auto-hiding the bar while hovered/focused; click on `Mute` toggles mute cleanly.
- [ ] In video and audio, click the volume gap for exactly 100 %, click the short segment for a boost, and drag across the gap to check the snap and the amber boost fill. Check 130 % at the right edge, from the focused keyboard controls and through UI Automation. Reopen at a saved level of 115 % and confirm the knob, tooltip and UIA value text show it.
- [ ] Time & Chapters: click `Elapsed` (`0:12`) or `Total` (`1:23:45`) to toggle remaining time (`−1:11:33`) and hover either for `"Mostra il tempo rimanente"` / `"Mostra il tempo trascorso"`; open a chaptered file, verify chapters are listed in the gear panel (`Capitoli` row with current chapter value) and in Playback ▸ Chapters, and picking one seeks reliably.
- [ ] Subtitles CC & Gear panel: open a file with subtitles and click CC (or press `C`) to see normal white icon colour when off and the `2 × 16` amber underline when on (toggling both primary and secondary subtitles off and back on); open a file without subtitles and confirm CC is at ~40% opacity, shows `"Sottotitoli non disponibili"` on hover, and does not respond to clicks. Click the gear button (or press Enter/Space on it) to open the `320` DIP glass panel `12` DIP above the bar right edge (gear rotates `30°`) with Speed, Subtitles, Audio (when >1 audio track), Chapters (when the file has chapters), and Sleep timer; open each sub-panel in place, verify the amber check, back navigation (`Left`/`Backspace`/`Esc`), picking an option closes and applies, and clicking outside or `Esc` at root closes (returning keyboard focus to the gear).
- [ ] Narrow window & Audio mode: resize down toward the minimum width (`480` DIP client) and confirm items disappear in order (`Pip` → `Cast` → `Total` → `Previous`/`Next` together → `Elapsed`) with `Seek ≥ 96` DIP and no overlapping controls; open an MP3/FLAC file and confirm the `660` DIP default audio window shows one clean row (`Previous · PlayPause · Next · Mute/Volume · Elapsed · Seek · Total`, optional `Cast`, no video-only buttons). At the `432` DIP audio minimum, hover or Tab onto the speaker and verify a `48` DIP slider and a seek track of at least `96` DIP. Click the speaker and volume track without changing playback position. At each hiding tier, verify the seek knob clears both neighbours at 0% and 100%. Start a seek drag right after leaving the speaker and hold the pointer still past the volume-collapse delay.
- [ ] Gear interaction: open with the mouse, press Esc, then Enter to reopen. Right picks the focused choice. Shrink the window with a late chapter focused and verify it stays visible. Right-click outside gear and verify the context menu opens after gear dismisses. Start loading a different file while gear is open.
- [ ] Tooltips & YouTube keys: hover buttons for `400` ms to verify `"Name (key)"` tooltips (`P`, `K`, `N`, `M`, `C`, `I`, `F`, etc.); verify `0`–`9` jump to `0%`–`90%`, `<` / `>` change speed (even on non-US keyboards), and `,` / `.` step frames when paused; inspect F1 shortcuts overlay.
- [ ] Narrator / UI Automation: Tab through the bar left to right, verify `Volume` exposes range/offscreen when collapsed, `Subtitles` announces toggle and disabled state, and `Previous` / `Next` / `Elapsed` / `Total` / `Settings` / `Pip` invoke properly. In gear, verify that categories announce their current values and the submenu owner reports expanded. Collapse it and check that focus returns to the category.

## macOS control bar (as on Windows)

- [ ] macOS control bar: open a video with chapters and subtitles in Lanterna for Mac. Check the single 60 pt row (Material icons, Previous/Next dimmed at the ends of the folder, subtitle button underlined when on and dimmed without tracks, gear turned while Settings is open, Picture-in-Picture button), hover the speaker to open the volume slider (it closes 400 ms after leaving), drag it past 100 % (gap, snap, amber boost, VoiceOver value up to 130), click elapsed and total, hover the seek bar for thumbnail, chapter name and time, jump chapters (PageUp/PageDown) for the on-screen chapter name, shrink the window to 480 wide for the hiding order, open an audio file for the single-row 660-wide window, and try C, comma, period, Shift+comma/period and the digits.

## Gear panel, tooltips and keyboard focus (macOS)

- [ ] Click the gear on the bar: a glass panel fades in at the bar's right edge, 12 pt above it, with Speed, Subtitles, Audio (two or more tracks) and Chapters (chaptered file). Pick a speed: it applies and the panel closes. Click outside, press Esc, or click the gear again: it closes. The bar stays while it is open.
- [ ] Open Subtitles, use Back or the left arrow, scroll a long chapter list with the wheel and with Page keys, Home and End. With Tab or the arrows the amber ring follows the rows.
- [ ] Hover each bar button for about 0.4 s: a tooltip "Name (key)" appears and goes when the pointer leaves or you click. Hover the elapsed time: "Show remaining time".
- [ ] Press Tab: an amber ring lands on the first control; Tab and Shift+Tab move it, Space or Return press it (the gear opens with its ring and returns the ring to the gear on close), Esc lets go. F1 lists these under "Keyboard focus".
- [ ] With VoiceOver on, move through the bar and the open gear panel: names, "selected" on the chosen row, Back reads the page title. With Full Keyboard Access on, Tab still works in dialogs.

## Linux control bar (as on Windows)

- [ ] On Linux (GNOME, Wayland and X11, scale 100 % and 200 %): the bar is one 60 px row with crisp icons; Previous/Next are dimmed when there is no neighbour; the volume slider opens when the pointer is on the speaker or when Tab focuses it, and shows an amber part above 100 % with a gap at 100 %; the gear opens the small gear panel above the bar (Speed, Subtitles, Audio with more than one track, Chapters when the file has them; Back row on pages; Esc steps back, then closes; click outside or the gear again closes) and stays lit while it is open, hovering any button for 400 ms shows "Name (key)", and Ctrl+, still opens the settings; CC shows an underline when subtitles are on and is dimmed when the file has none; Picture-in-Picture starts from its button.
- [ ] Hover the seek bar of a chaptered video: thumbnail, chapter name and time stack as on Windows. Clicking the elapsed or total time switches to the remaining time.
- [ ] Narrow the window step by step: Picture-in-Picture, Cast, total time, Previous/Next and elapsed time hide in that order, and the seek bar never shrinks below its minimum.
- [ ] Audio file: the compact window opens 660 px wide, cannot be narrower than 432 px, and has one row with a slider that opens.
- [ ] Keys: `C`, `0`–`9`, `,` and `.` (paused), `<` and `>`; the shortcuts panel lists them.
- [ ] On Linux, with a file that has two subtitle tracks: the Subtitles menu shows Delay, Appearance, Second subtitle and Sync with audio in that order; picking a second track shows both lines (the second above the control bar's lift), its Delay and Position submenus move it, and the choice comes back when the file is reopened; for a translated subtitle, "Also show the original" shows the source language; the gear's Subtitles page has the same Second subtitle row.
- [ ] On Linux, with a video whose subtitles are late: Sync with audio shows "Syncing subtitles (N%)" in the pill above the bar (or as a notice when the bar is hidden), Cancel stops it, a finished run says how far the subtitles moved and selects "Synchronized subtitles", Undo synchronization brings the original back, and the subtitle file on disk is unchanged. Changing file, track or closing the window stops the work.
- [ ] On Linux, cancel a synchronization at the last moment, when the percentage reaches 100: either nothing changes, or the synchronized track is selected and Undo is offered.
- [ ] On the Mac, start a synchronization on the same file, cancel it, start it again at once: the pill shows only the second run's percentage.

## Pictures, log colours and screenshots on macOS and Linux

- [ ] On a real Linux PC, zoom a photo and an SVG above 100 % and rotate a photo: no thin black or white lines across the picture. The test container shows them because it has no graphics card.
- [ ] On the same PC, save a screenshot (Ctrl+S) of a 360° video, of a video with Video ▸ Log colors on and of a rotated photo: the file shows what is on screen, upright and complete. Repeat with `LANTERNA_VIDEO=offload`.
- [ ] On a Mac with an HDR screen, play an HDR 360° video and press ⇧⌘S several times: the video does not stutter, nothing flashes, and the saved colours look right on a normal screen.
- [ ] On macOS and Linux, use Video ▸ Log colors on a real S-Log3, V-Log, D-Log or Apple Log recording: the colours look natural, and the choice is still there when the file is opened again.
- [ ] On the Mac, in Video ▸ Log colors ▸ load a LUT file and in the panel that loads subtitles, choose "All files" in the Format menu: files with any extension can be selected.
- [ ] On the Mac, zoom a photo with a two-finger pinch and with the wheel: the point under the pointer stays still.

## 3D models

Files to try: any `.obj`, `.stl`, `.ply`, `.gltf`, `.glb`, `.fbx`, `.3mf`, `.usdz`, `.usdc` or `.usda`, best a large one and one with textures.

- [ ] On Windows, with a real mouse and keyboard: drag turns the model and it slows down gently after a quick release; Shift + drag and the middle button move it; the wheel zooms where the pointer is; Ctrl + arrows turn it; W, Space, Ctrl+0, I and double click do what the shortcuts panel (F1) says.
- [ ] On a Mac: the same with the trackpad (two-finger pinch zooms, ⌥ + arrows turn), on a Retina screen the edges are smooth, and the model stays in place while the window is resized and in full screen.
- [ ] On a real Linux PC (Wayland and X11): the same, also with `LANTERNA_VIDEO=offload`, and on a PC with two graphics cards.
- [ ] With a touch screen: one finger turns, two fingers zoom.
- [ ] Layers, with `samples/models/gltf/DamagedHelmet` (colour, relief, metal, glow and shadows): the model first shows plain, then the textures arrive. Keys 1 to 5 switch colour, relief, metal, glow and shadows; with 1 off the helmet is grey clay, with 4 off the visor lights stop glowing. The menu (right click ▸ 3D models ▸ Layers) shows five checked entries with their keys, and they follow the keys.
- [ ] Compressed models, with `samples/models/gltf/CarConcept/glTF-KTX-BasisU-Draco`, `BrainStem/glTF-Meshopt` and `CarConcept/glTF-WEBP`: each opens as fast as its plain variant and looks the same, textures included.
- [ ] FBX and 3MF, with `samples/models/fbx/threejs/monkey.fbx` (its checker texture sits in `monkey.fbm/`), `samples/models/fbx/ufbx-data/blender_340_z_up_7400_binary.fbx` and `samples/models/3mf/3mf-samples/sphere_logo.3mf`: each opens upright, the monkey and the sphere show their textures, and a 3MF from your own slicer shows its colours. Double-click a `.fbx` and a `.3mf` in Explorer, Finder and a Linux file manager: Lanterna is offered in "Open with".
- [ ] USD, with `samples/models/usd/blender/blender_suzanne_tex.usdz`, `samples/models/usd/usd-wg/CesiumMan.usdz`, `samples/models/usd/usd-wg/BrainStem.usdz` and `samples/models/usd/blender/blender_multi_instances.usdz`: each opens upright with its textures and the right shape, Information (I) says `USDZ`, and a `.usda` or `.usdc` beside its own textures shows them. Double-click a `.usdz` in Explorer and Finder: Lanterna is listed in Open With and is not the default (Preview keeps it on the Mac).
- [ ] Click the gear (Settings) of the bar with the helmet open: five switches; click several in a row: each one changes the picture and the panel stays open. Esc or a click outside closes it.
- [ ] Point clouds, with `samples/models/points/open3d/EaglePointCloud.ply` and `samples/models/points/synthetic/surface-5m.ply`: they open at once and show as dots in the file's colours; dragging stays smooth and the whole cloud returns when you let go; W does nothing and the wireframe button is off; Information (I) shows Points and no Triangles.
- [ ] Open a bare model (`samples/models/stl/3DBenchy.stl`): the gear is off, keys 1 to 5 do nothing and there is no Layers submenu. With `samples/models/casual-effects/crytek_sponza/sponza.obj` (bump maps), relief shows bricks with depth.
- [ ] Switch glow off on the helmet, then open another model with Next: it opens with glow off if it has that layer, and the gear shows it unchecked. Closing and starting the app gives all layers on again.
- [ ] Leave the turntable running, then minimise the window: the processor and the graphics card go quiet; the turntable goes on when the window is back.
- [ ] Open a model, then a video, a photo, a song and the model again with Previous and Next: each has its own bar, nothing of the previous file stays on screen, and the video starts as fast as usual.
- [ ] Move the window between two screens with different scaling while a model is open: the model stays sharp.
- [ ] Open an `.obj` without its `.mtl` or textures: the model shows in plain colour, a notice says that files are missing, and Information (I) names them.
- [ ] Open a few models, then go back to the start screen: "Continue watching" shows a picture of each. On the Mac and on Linux, Now Playing and the media controls show it too.
- [ ] After installing, right-click an `.obj`, an `.stl`, a `.glb` and a `.3mf` in Explorer, in Finder and in a Linux file manager: "Open with" lists Lanterna, and the default program is the one it was before. On Windows, Settings ▸ Apps ▸ Default apps ▸ Lanterna lists the 3D types, and uninstalling removes them.

## Photo editor

Work on copies of your photos.

- [ ] On each system, open a phone photo and press E: the panel opens at once. Move the sliders of Light and Color, bend a curve, choose an effect: the picture follows without delay. Hold the compare button: the original shows.
- [ ] Crop: drag corners, sides and the inside of the frame, choose a shape, straighten, turn and mirror. Zoom and pan the picture and resize the window: the frame stays on the picture.
- [ ] Save a copy and open it in another program: it looks as in the editor, upright, with date and camera. Then Overwrite on a copy of an iPhone, a Samsung and a Pixel photo: the question names what would be lost, or says why it is refused.
- [ ] Edit a HEIC and an AVIF that have transparent parts: rotate and crop, save a copy and open it on a chequered background in another program. It is a PNG, transparent where the original was (the preview in the player is opaque). A HEIC without an alpha channel still gives a JPEG.
- [ ] With unsaved changes press Next, open another panel, open a file from the file manager, close the window (on the Mac also Command+Q and Log Out): each asks first, and "keep editing" changes nothing.
- [ ] Use the editor with the keyboard only, then with NVDA or Narrator, VoiceOver and Orca: every slider, tab and button has a name and says its value.
- [ ] On Linux with Orca, open the Crop tab of the editor, then zoom, turn and resize the window: the crop frame follows the picture at once, not a moment late. With Orca or Narrator, ask to close with unsaved changes: the question is read once, and again only if its words change.
- [ ] On a Mac with an HDR screen and on a real Linux PC with an Intel, AMD or NVIDIA card: the colours do not jump when the editor opens or closes, and saved copies match the preview.

## Pictures: associations, HDR, motion, 360 and touch

- [ ] Windows, after installing: right-click a `.jpg`, a `.heic`, a `.cr2`, a `.jxl` and an `.svg` in Explorer: "Open with" lists Lanterna with its icon. Settings ▸ Apps ▸ Default apps ▸ Lanterna lists the picture types, except SVG and PSD. The default for pictures is still the program it was before; uninstalling removes the entries.
- [ ] macOS: Get Info on a `.png`, a `.heic`, a `.nef` and an Insta360 `.insp` ▸ Open with: Lanterna is listed; the default stays the one it was.
- [ ] Linux (Flatpak and a native desktop): right-click a `.jpg`, a `.webp`, a `.avif` and a `.dng` in the file manager: "Open With" lists Lanterna and the default application is unchanged.
- [ ] On each system, open a folder with a video, a song and three pictures from one picture: Left and Right walk through the pictures and the video, not the song; Space starts a slideshow that plays the video to its end. Opened from the video, the list has only the video.
- [ ] On a PC or Mac with an HDR screen (HDR turned on), open a phone photo with a gain map (a JPEG, and the HEIC of an iPhone): it is brighter in the highlights than on an ordinary screen. Move the window to an ordinary screen: it goes back to SDR without a flash. A screenshot of it is the SDR picture.
- [ ] Open a Google, Samsung and iPhone motion photo (with its `.mov` beside it): the Motion button appears, the clip plays once with sound, and the photo comes back as it was. L does the same. Next and Previous do not stop on the `.mov`.
- [ ] Open a 360 photo and an `.insp`: the picture is a 360 view with a level horizon and no step where the two lenses meet; drag, keys and wheel look around, and Zoom and Rotate of the bar are off.
- [ ] On copies: turn a JPEG, an iPhone HEIC and a TIFF with R, wait a second and open each in another program: it is turned, and the HEIC's thumbnail too. Do the same with a read-only copy: a notice says that the rotation was not saved and the file is unchanged. Turn an iPhone photo and a HEIC four times: the picture never disappears.
- [ ] I opens the information panel with the format, size, camera and exposure; a photo with a place says only that it has one, never the coordinates.
- [ ] Touch and gestures: pinch a photo on a Mac trackpad and on a Linux touch screen or touchpad: the point under the fingers stays still. On Windows a touch screen has no pinch; the wheel and the bar buttons zoom.

## Linux: 360 video and photo edit on the shared passes

Only a real graphics card (not llvmpipe) shows what the software checks cannot: precision, speed and the window sharing the GL context with mpv. Try X11 and Wayland, and the offload path (`LANTERNA_VIDEO=offload`) besides the default one.

- [ ] A 360 video in the window and in full screen: the picture is right side up, not mirrored, with the same colours as before; dragging with the mouse and the keys stays smooth, and so does the zoom.
- [ ] Play a 360 video whose size differs from the window for a few seconds, then resize the window: the view always fills it. Open a flat video after a 360 one and back: no stripe or stale picture, and the 360 view still works.
- [ ] A 360 screenshot (view and full frame) is upright and has the picture of the window.
- [ ] Photo editor preview: crop, curves and colour changes show at once while dragging a slider, without stutter, in the window and in full screen; leaving the editor shows the plain picture.

## macOS: 360 video and photo edit on the shared passes

The software checks of CI cannot show the HDR layer, the speed or the layer sharing the GL context with mpv. Use a Mac with an HDR (EDR) display and an HDR 360 file, besides an ordinary one.

- [ ] A 360 video in the window and in full screen, SDR and then HDR on the EDR display: the picture is right side up, not mirrored, with the same colours and brightness as before; dragging with the mouse and the keys stays smooth, and so does the zoom. A 360 video wider than 8192 pixels is as sharp when zoomed in fully as before.
- [ ] Play a 360 video for a few seconds, then resize the window, pause and drag: the view always fills it and redraws while paused. Open a flat video after a 360 one and back: no stripe or stale picture, and the 360 view still works.
- [ ] A 360 screenshot (view and full frame) is upright and has the picture of the window, also while the video is paused and also on the EDR display.
- [ ] Photo editor preview: crop, curves and colour changes show at once while dragging a slider, without stutter, in the window and in full screen, also on the EDR display; leaving the editor shows the plain picture.

## Items still open in the plan that depend on you

- [ ] Taskbar (phase 3, Windows): check the button icons in the preview and the progress on the Lanterna button. The taskbar is hidden on this PC; the ready-to-use script is `windows/tools/check-taskbar.ps1`.
- [ ] Code signing certificate: purchase it, then sign the installer and program for the first public release.
- [ ] Phase 4 (macOS) and UniFFI bindings for Swift: a Mac is needed to build and test.

### Linux: series, next episode and sleep timer

- [ ] Open an episode with chapters named like an intro, recap and credits (`Show S01E01 Title.mkv`, plus an S01E02 beside it): the playlist panel lists "S01E01 · Title". An amber "Skip intro" pill sits bottom left above the bar and skips on click or X; with "Auto" it counts down and offers Undo; with "Never" no button shows but X still skips. Settings has the rows "Skip intro and credits" and "Next episode automatically".
- [ ] In the credits an amber "Next episode" pill fills left to right on the bottom right. Click or Enter starts the next file; Esc shows "Next episode cancelled" and the credits skip comes back; letting it fill starts the next file. The last episode shows no next button. Tab reaches the pills after the bar and Orca reads their names.
- [ ] Linux: with two long episodes, press I (picture-in-picture) before the credits, during the countdown or after it, and let the file end: no button shows in the small window, and the next episode starts once and stays in the small window. The last episode, or one cancelled with Esc before entering, stops at its end.
- [ ] Press T to cycle the sleep timer, or use Playback ▸ Sleep timer or the gear's Sleep timer row. With "end of this file" and "Then pause" playback pauses at the end; "Then close Lanterna" closes the window. "Then suspend the PC" and "Then shut down the PC" only appear where logind allows them: at the end a dialog counts 30 s with Cancel (default) and "Do it now"; Cancel or Esc leaves the PC on. Let it run out once on a spare machine. While the countdown shows, open another file (file manager, drop, second instance): the dialog closes, "Sleep cancelled" shows and the PC stays on.
- [ ] On Linux, open the first of three or more episodes of one show in a folder (`Show S01E01.mkv` ...) that have no intro chapters. Playback ▸ Series intro: "Mark intro end here" and "Forget..." are dimmed. At the start of the opening choose "Mark intro start here" (or press Shift+X): "Intro starts at 0:xx". At its end choose "Mark intro end here" (the entry shows the start time) or press Shift+X again: "Learning the intro...", then "Intro marked. Looking for it in the other episodes...", then "Intro found in N of M other episodes". Open the other episodes: "Skip intro" appears at the start of their opening and jumps to its end; an episode with a different opening offers nothing; "Auto" skips after 3 s; "Never" shows no button. The search does not slow playback (it runs at low priority). Changing the audio track, opening a file from another folder or starting a cast stops a search in progress.
- [ ] "Forget the intro of this series" removes the button at once and in the other episodes; marking again replaces the mark; closing and reopening Lanterna keeps the mark. A file with an intro chapter keeps the chapter's range.
- [ ] File icons: on a Mac, build and open the app, then in Finder check that a `.mp4`/`.mkv` shows the Lanterna video icon, a `.mp3`/`.flac` the audio icon and an `.insv` or `.osv` the 360 icon (after `lsregister -f Lanterna.app` or a relaunch of Finder if the old icon sticks). On Linux, install with `linux/tools/install-local.sh` (or the Flatpak), log in again if needed, and check that `.insv` and `.osv` files show the 360 icon in the file manager and offer Lanterna in "Open with"; `.mp4`, `.mkv` and audio keep the icon theme icons by design.
- [ ] Start screen with Continue watching rows (all three apps): the small lantern stays visible centred above the title, with the title, button, heading and rows centred as one group. Make the window shorter: rows disappear one by one while the lantern stays; when not even one row fits, the big lantern with the hint returns. Hover, click and Tab on rows still work, and an error message appears above the lantern.

## Linux: addresses, passthrough and statistics

- [ ] On a real Linux desktop, open a real MP4 over HTTPS from Open ▸ Address… (Ctrl+L) and paste a real HLS address with Ctrl+V over a video and on the empty screen. Check there are no seek previews for the live stream and that it appears in recents without a thumbnail.
- [ ] With a Flatpak and a system build, play AC-3 with an HDMI or S/PDIF receiver and passthrough on. Check the receiver identifies the bitstream and that the slider, speaker, volume keys, Audio menu line, screen reader and a media-key volume change all show the receiver notice. Check what happens when that libmpv has no S/PDIF muxer: the volume should keep working.
- [ ] Open Statistics on a real 4K HDR video; compare the values with the media, copy the report and read the paste. With an address that has dummy credentials and a query, check the panel, the copied report, the window title and the log show none of them.
- [ ] Check Statistics with a screen reader and at high DPI, and that opening the panel, changing file and closing it leaves no timer running.
- [ ] On Linux with passthrough on and an AC-3 file, unplug the receiver (or pick an output that refuses the bitstream) while it plays and at start: the sound should come back decoded within a few seconds, the volume and mute work again, and the next file tries the receiver again. Mute before the receiver starts and check the speaker button turns it off.

## Files chosen together (all platforms)

- [ ] Choose three short videos in the Open dialog, then drop three on the window, then select three in the file manager and open them (on Windows with Enter: they arrive as a burst): each time they play one after another, and the last one stays on its last frame.
- [ ] Open one video of a folder with several: at its end it stays, and the next one does not start.
- [ ] With three files chosen together, press Next, Previous and a row of the playlist panel, and turn shuffle on: at the end of each file the next one of the list still starts. With Repeat folder the first one follows the last; with Repeat file the same file goes on.
- [ ] Choose two episodes together and turn the setting for next episodes off: the second one starts at the real end of the first. With the setting on, the countdown shows as usual and the second one starts once. Press Esc during the countdown: playback stays at the end of the first.
- [ ] With two files chosen together, ask for generated subtitles near the end of the first, with the models not downloaded: the question about the download stays, the second file waits, and it starts once the question is answered. With the playlist panel or the settings open instead, it starts at once.
- [ ] Put a damaged file between two good ones and open the three together: the error shows and the third one plays, with the window, full screen or picture-in-picture as it was.
- [ ] Cast the first of three files chosen together to a real TV: at its end the TV plays the second, then the third, nothing is heard from the computer in between, and after the last one the cast ends with its notice. Stop the cast during the second file: it goes on in the window from there.
- [ ] Cast one file to a real TV, let it end there, then open another file by hand: it plays at once in the window. Pause a file, cast it, pause it on the TV, stop the cast and open another file: that one opens paused.

## Conversion of sound (all platforms)

- [ ] Convert an album of FLAC files with covers to MP3: every file has its title, artist, track number and cover, the album plays in order and nothing is heard wrong at the start or the end of a song.
- [ ] Convert an audiobook with chapters to M4A (WAV and FLAC hold no chapters): the chapters are there with their names, jumping to one starts at the right words, and the length is that of the original.
- [ ] Convert the sound of a film whose sound starts later than its picture to WAV and to M4A at Medium (at High an AAC sound is copied, without the silence): the new file begins with silence, lasts as long as the film, and in M4A a chapter starts at the same words as in the film.
- [ ] With a split camera recording open from its first part and a sound track that is not the default playing, add only a later part to the list and convert it: it has the track you were hearing.
- [ ] Convert the sound of a film with several sound tracks to M4A while one that is not the default plays: the new file has the track you were hearing, and a chapter falls where it does in the film.
- [ ] With the conversion panel open on that film, change its sound track, then press "Convert": the new file has the track chosen last.
- [ ] Open some of the new files (MP3, M4A, Opus, FLAC) in Windows Media Player or Music: they play, seek, and show title and cover.
- [ ] Copy the same files to a phone: they play, with their tags, cover and, for the audiobook, chapters.
- [ ] Convert a file whose sound is HE-AAC v2 (stereo made from one channel, as some web radio recordings are) to WAV and to MP3: the new file is stereo, at the right speed and pitch, and as long as the original.
- [ ] Convert the sound of a real TV recording (a TS with breaks in its signal) to M4A and to WAV: it converts, it is as long as the recording or the end says it was damaged, and the sound is still with the picture's times at the end.

## Conversion of pictures (all platforms)

- [ ] Convert a folder of iPhone photos (HEIC, portrait and landscape) to JPG: every one is upright, has the colours, date and place of the original, and opens in the system's viewer.
- [ ] Convert a folder of screenshots to WebP and a camera RAW file to TIFF: the new files open in the system's viewer and look like the originals.
- [ ] Convert a transparent PNG to JPG: the panel says before the start that it gets a white background, and it has one.
- [ ] Convert an animated GIF to WebP, and that WebP to GIF: both move as fast as the original and repeat as often, in Lanterna and in a browser.
- [ ] Convert photos to AVIF and open them in a browser, in the system's viewer and on a phone.
- [ ] Add a CMYK JPEG, an EXR and a cut picture with good ones: each is listed as failed with its reason and the others are converted.

## Size of pictures and videos (all platforms)

- [x] Windows, in a release build with a real mouse and keyboard: a list of pictures and videos, some larger and some smaller than 1080p; try each size and Custom with − and + (pointer, then Tab and Enter), convert the batch and open the new files; the two chosen sizes are there after the app is started again.
- [ ] Windows with an AMD, an NVIDIA and an Intel graphics card: convert a 4K SDR clip, a 4K HDR clip and a phone clip filmed upright to MP4 and MKV at 1080p, then 720p. The card encodes (the end does not say it was done without it), the new files play, are upright and in proportion, the HDR one is still HDR, and they are smaller than at Original. (done: AMD Radeon RX 6700 XT, with made-up 4K SDR, HDR and upright clips with sound, and with a real 4K HDR10 clip, a real HLG clip of a phone and a real upright 4K clip of a third of a second; open: NVIDIA, Intel)
- [ ] Linux with VA-API, on a real Intel or AMD card: the same clips, the same checks.
- [ ] VoiceOver, Narrator and Orca on the size row: each size is read with its group and the chosen one is said; with Custom, after − or + (pointer and keyboard) the new longest side is heard once, and no other side is said as if it were the chosen one. (done: on Windows, the names and the chosen state given to a screen reader, read by a tool; open: listening, on all three)
- [x] A real Dolby Vision file made smaller: with no base (profile 5), from MP4 to MKV at High, the panel says before the start that it keeps its size, and the new file does (to MP4 it is skipped, as it is one already); with a base (profile 8) it comes out smaller, with the colours of its base. (done: on Windows, one clip of each profile, 5 and 8.1)
- [x] A real anamorphic file (a DVD title) made smaller: the new file has the shape seen in the player, with its longest side at the size chosen. (done: on Windows, two clips of a PAL DVD in 16:9 and a recording of a JVC camcorder, at 640)
- [x] A real interlaced recording (TV or camcorder) made smaller: no "comb" lines in moving scenes. (done: on Windows, Canon AVCHD 1080i and a JVC camcorder)

## After the code audit: rules moved into core (all platforms)

Short checks on real devices. Everything below should look and behave as before.

### Windows

- [ ] Open a folder of videos, connect the phone and press Next on the phone twice quickly: only one file is skipped, and the phone shows nothing to press between the two files. Press Next twice quickly on the keyboard: it still steps twice. Click a row of the playlist panel: the phone waits for the new file too. Step through photos with the arrows: the bar, gear and menus do not dim between photos.
- [ ] Open a damaged `.glb`, an unsupported camera RAW file and a missing path while a video plays: each shows its own notice and the video goes on.
- [ ] Open a 360° video and drag the view: the picture follows the pointer; the shared shader gives the same picture as before.
- [ ] With Narrator on, move over the control bar, the menus and the setup window: every control is read with its name, role and value.
- [ ] Start an update download, disconnect the network for a minute (or stop the app), then start again: the download resumes and does not start from zero.
- [ ] Start casting for the first time: the firewall question appears once and the cast works after answering it.
- [ ] Sign out of Windows during a cast and sign in again: the TV does not keep playing from a dead session.
- [ ] With generated subtitles on, switch the audio track twice quickly: the subtitles end up matching the final track.
- [ ] Open a video, then press Win+K or open the volume flyout: the media panel shows its title, a picture of the video and the position. Open a picture: Play and Pause are greyed out. Set the speed to 2x: the position in the panel moves twice as fast. Open a 3D model: its still picture shows; open a song, then a video: the cover gives way to the frame, never the other way round.

### macOS

- [ ] Press Next on the phone twice quickly (and click a playlist row): only one file is skipped, and the phone shows nothing to press until the new file has loaded, and the bar does not dim. Press Next on the last file without repeat: the phone is not left waiting.
- [ ] Open the menus while a file is loading: they open, and the entries that need a loaded file are off.
- [ ] Enter picture-in-picture: the small window has the same size as on Windows and Linux and keeps it after reopening.
- [ ] Open a network stream whose length is unknown at first, with Control Center open: once the length is known the bar in Now Playing shows it without waiting for a pause or a seek.
- [ ] Turn on automatic translation for the first time: the model download asks first and, once done, the translated subtitles appear.
- [ ] Run `Lanterna a.mkv b.mkv` from Terminal: both files go to the playlist and the second one starts at the end of the first.

### Linux

- [x] Play a video with a media panel open (a phone, or the desktop's), then open a missing file: the error shows, the video goes on and the panel keeps its title and cover. Open a file named `address.mp4` that does not exist: the notice is the file one, not the network one. (with a song)
- [ ] With Orca on, move through the menus: each entry is read with its name and state.
- [ ] In the Flatpak, open the subtitles row of the gear panel: it shows the same rows as the system build.
- [x] Play audio with a cover: the media panel of the desktop shows the cover picture. (read from the MPRIS data)
- [ ] Open a folder of three files and switch the repeat mode to the folder: on the last file the Next button of the desktop media panel (and the keyboard key) is available and plays the first; switch repeat off and it goes grey again. Do the same toggling shuffle. (done from the MPRIS data; open: shuffle)
- [ ] Open a stream whose length is unknown at first: when the length is known the media panel shows it without seeking.
- [ ] Set the sleep timer to suspend: the countdown shows, then the PC suspends and wakes without the player running again by itself.

### Level with Windows after 1.0.0

macOS (tried in the running app on 2026-12-25, in the background on an isolated copy; the open lines are what could not be tried that way):

- [x] With the window in the Dock, open a video from outside the app (tried with the `open` command, which sends the same request as Finder): the window comes back with it.
- [x] Sleep timer "Sleep the Mac", window in the Dock: at the end the window comes back with the question, and Cancel sends no sleep request (the request itself was replaced by a log line for the try).
- [ ] The same timer left to run out: the Mac really goes to sleep.
- [x] Press Tab during playback until a control has the focus ring (with the bar hidden the first Tab only shows it): the bar stays. Press Esc: it hides again after a moment.
- [ ] The same in full screen, and with a click on the video instead of Esc.
- [x] Window size Custom, first run: videos of different shape one after the other all fit the window. Then snap it to half of the screen: the next video leaves it alone.
- [ ] Window size Custom: drag the window by its title bar: the next video leaves it alone. The green button and a display unplugged do not count as a choice.
- [x] Mute, then press the down arrow on the speaker button reached with Tab: it stays muted. The up arrow brings the sound back.
- [ ] Mute, then press the down arrow on the volume slider reached with Tab, or lower it with VoiceOver: it stays muted.
- [x] Open Settings and press D (clearer dialogue): the row changes.
- [ ] Right-click with Settings, Playlist or Statistics open: the panel closes and the menu opens. A Control-click on a bar button only closes the panel.
- [x] Let the countdown of Next episode end, also in Picture-in-Picture (files longer than 30 seconds): the next episode starts.
- [ ] Rest the pointer on Skip and on Next episode: the tooltip sits above the button.
- [ ] In Settings turn off "Look for TVs automatically", restart Lanterna and open a video: no cast button appears, and Cast to TV in the menu offers only "Look for TVs". Choose it (on a Mac, opening the submenu searches): the TV is found and casting works. Turn the setting on again: the TV appears by itself.
- [ ] On a Mac that never searched for TVs, right-click the video: no question about the local network. Open "Cast to TV" there: now macOS asks, and the TVs appear. No question may come from a ⌘ shortcut or from opening a file: until 2026-12-26 AppKit's look through the menus for a shortcut started a search.

Linux (tried on a virtual screen, not on a real desktop):

- [ ] On GNOME, window size Custom: snap the window to half of the screen and open another video: the window stays there.
- [ ] While a video plays on the TV, press X: "Nothing to skip here". The same on Windows.

### Same behaviour on the three apps

- [ ] macOS and Windows: with a video in full screen, go to one of another shape, then leave full screen: the window takes the new shape once, without a second jump. The same with a maximised (zoomed) window and with Picture in Picture.
- [ ] macOS: change "Window size" in the settings with a video open: the window follows at once; in full screen it follows on return; Custom leaves it alone.
- [ ] macOS: force an aspect ratio, then open Picture in Picture: the small window has that shape, and follows when the ratio changes.
- [x] macOS: one 360 video with two subtitles: both show flat, the second smaller and above the first, and stay flat while the view turns (tried on 2026-12-25).
- [ ] macOS: open a 360 video with subtitles, then another one: the text is flat at the bottom, never bent with the picture, and rises with the bar. A flat video after it has its normal subtitles. Linux: the same with two 360 videos in a row. On both, choose a second subtitle: it shows flat and smaller above the first one, and Position moves it.
- [ ] macOS: the long hints in the settings are read whole, and nothing overlaps while the panel scrolls.
- [ ] macOS: while casting to a TV, press the right arrow three times quickly: the TV jumps three steps.
- [ ] macOS: start the app from the terminal with `LANTERNA_LOG=debug`: the lines of the core are printed.
- [ ] Start screen on the three apps: the pictures of recent files fill their frame and are not stretched, music covers included.
- [ ] Windows, Narrator or NVDA: the seek bar says "time of duration", and does not speak every second while the video plays.
- [ ] Linux, Orca: a choice that is off in the settings is said to be unavailable.
- [ ] macOS: mute, then press volume up or scroll up: the sound comes back. Volume down leaves it muted.
- [ ] Windows, with a receiver that gets the sound undecoded: mute before opening the film, then turn the mute off with the key and with the speaker button: both work, and mute cannot be turned on again.
- [ ] Linux: open the shortcuts panel with the mouse and press Space or Enter: it stays open. After Tab shows the focus ring, they close it.
- [ ] Linux and macOS: with the gear panel open, change the sleep timer from the phone or a key: the row in the panel follows.
- [ ] Repeat one file on the three apps: it starts again at the end; turned off, the next file plays.
- [ ] Unplug the chosen audio output while playing, then plug it back: the sound moves to the default output with a message, then returns.

### Series and sleep timer: the same on the three apps

Run these on Windows, macOS and Linux with `samples/series/` (the checks above give the details of each button).

- [ ] Skip with Undo: set the skip mode to Automatic and let the recap of E01 be skipped; press Undo (or X): playback goes back to the start of the chapter, and the button does not come back for it.
- [ ] Let the credits of E01 run: the "Next episode" button fills and E02 starts; repeat and press Esc: playback stops at the end of E01 and the skip button for the credits returns.
- [ ] Sleep timer of 1 minute with "Then pause": it pauses, the countdown and skip buttons stay hidden; resume playback with the key: they work again. Set "End of this file" at the end of E01 with "Then pause": it pauses and E02 does not start, whatever you do for the next seconds. Resume: the next episode does not start by itself either.
- [ ] Sleep timer with "Then suspend" (or shut down): the question counts 30 s and the notice shows the seconds. Cancel keeps the computer on; run it again and press Esc: the same; then let it run out, or press "Do it now". Windows leaves the text of the dialog unchanged, the other two update it.
- [ ] Start a long conversion, then a 15 minute sleep timer with "Then shut down" (save your work first): at its end playback pauses and one notice says the computer will shut down when the conversion ends; cancel the batch: the 30 s question appears, press Cancel. Repeat and resume playback while it waits: "Sleep timer cancelled", and the end of the batch shuts nothing down. Repeat and choose "Then pause" while it waits: the same. With a short idle sleep time set in the system, let a conversion end and leave the question alone: the computer does not sleep before it shuts down (save your work first). On Windows, put the PC to sleep by hand with the question open and wake it a minute later: it does not shut down.
- [ ] Play a video for a minute, set the timer to suspend (or shut down) and let it go (shutdown: save your work first). After waking or starting again, open the same file: it resumes where it was, the volume is the one before the fade, and "Recent files" shows the same position.
- [ ] Mark the intro in E01 (Shift+X twice), then open E02: its intro button appears within a second; after "Forget the intro" it is gone in both. Do it with the intro-by-sound sample on each system.
- [ ] Cast the first of two files chosen together to a TV: at its end the second starts on the TV; with a speech question open at that moment it waits for the answer.

### Casting to a real TV (any platform)

- [ ] Press stop while the TV is still loading: the app returns to local playback with no error and no stuck spinner.
- [ ] Open another file during a cast: the TV changes to the new file.
- [ ] Close the app during a cast: the TV stops.
- [ ] Use the TV remote (play, pause, volume, seek): the app shows the same state.

## macOS: settings, statistics, picture information and phone remote paint the core's panel

These four panels now take their rows, sizes, hit tests and VoiceOver items from the core, as on Windows and Linux. Look at them on a Mac, with the settings open in a window that is short enough to scroll and in one that is tall.

- [ ] Statistics, picture information and the graphics card row show their value as dim wrapped text with no box; a long value shows whole and the row grows with it.
- [ ] A switch with a hint (automatic translation, save subtitles next to the video): the hint sits 4 points under the label and wraps at the full width; the row is about 5 points taller than before; the switch and its click area are where the label is.
- [ ] The footnote at the bottom of the settings is never cut off, also in the longest language.
- [ ] A dimmed choice (translation model without an Apple chip, speech Accurate without a graphics card) and the disabled copy button of the statistics do not light up under the pointer, do not press and are skipped by the keyboard.
- [ ] Page Up, Page Down, Home and End scroll the four panels. While one is open they no longer go to the previous or next chapter.
- [ ] The phone remote panel: its link, code and phone rows are 2 to 4 points taller than before; the QR code is sharp (whole pixels) and the panel opens on the copy button.
- [ ] VoiceOver: the order is close button, then the rows from top to bottom (a stepper reads its previous arrow, its value, then its next arrow; the picture and phone facts come last), with the same names and values as before; pressing a switch, an arrow or a choice through VoiceOver changes it.
- [ ] Changing the interface language with the panel open relabels it and keeps the scroll and the keyboard focus.
- [ ] Hover, press and the keyboard ring still look as before; Esc closes the panel; the statistics copy button still puts the report on the clipboard.

## 360 look and orientation sphere in core

Everything below should look and behave as before; only the code moved.

- [ ] On Windows, Linux and macOS open a 360 video and drag the view with the mouse: the picture follows the pointer, and a fast flick coasts and slows to a stop. Press the mouse, hold still for a moment and release: no coast.
- [ ] On the same three, drag, release with a coast and press R (or click the orientation sphere) while it coasts: the coast stops and the view eases back to the first view in about a quarter of a second, ending exactly on it. Press a Ctrl+arrow (Option+arrow on macOS) or zoom during the return: it stops where it is.
- [ ] On Windows, after a coast or a reset ends, the app is idle again (no animation timer running): check CPU use in Task Manager with the 360 video paused.
- [ ] On the three apps open another 360 file while a coast or a reset runs: the view stops at once and the new file starts from its first view.
- [ ] On the orientation sphere of a 360 video: the red, green and blue axes, the front letter, the dashed far half of the circles and the soft light look as before at several views (looking up, down, turned, tilted), and the hover shade appears under the pointer. On macOS the content stays inside the round glass.
- [ ] On the three apps, with the controls hidden, turn the view with a coast: the sphere shows the new direction as soon as the controls come back.
