# Core consolidation: the remaining shared parts

- Goal: rules that the three apps repeat move to core. What the apps do today is the expected result, except for the listed faults.
- Each step is one small pull request into `initial-development`, merged when Windows, Linux and macOS are green.
- Open choices that stay as they are in each app: picture-in-picture shape of 360 video, aspect ratio kept for the next file, amber zoom button, line under the CC button.
- A part that turns out not to be worth it is closed here with the numbers, not forced.

## 1. Media session (media keys, Now Playing, MPRIS)

- [x] Core model: status, active buttons, when the position is sent again, which picture is used
- [x] Windows: Play and Pause active only when the file can play, speed sent, a video has a picture
- [x] Linux: Next follows the repeat mode, the length of a stream is updated
- [x] macOS uses the same model through the bridge
- [x] Merged

## 2. Failure kinds of an open

- The steps from the chosen paths to the file to open stay in the apps: the shared pieces are core functions already, the 15 to 25 lines left per app differ on purpose, and one rule for them would need four switches to save about 20 lines per app.
- macOS already tells a refusal from a failure by type; the bridge would grow by about 35 lines to save 10, so it stays.

- [x] One list of reasons for a failed open in core, used by Windows and Linux; no app reads the words of a message
- [x] Linux: an unexpected failure is no longer treated as a refusal
- [x] Linux: a file whose name starts with "address" gets the notice of a file; after a refusal the media controls show the playing file again
- [x] Merged

## 3. Subtitle sync runner

- [x] Prepare, run, progress, cancel and outcome in core; the result is applied by the app on its command queue, undo stays in the apps
- [x] Three apps on it
- [x] Merged

## 4. Phone remote and cast notices

- Not moved. The rules of the phone (`RemoteInput::state`, `RemoteInput::allow`, `FileWatch`) are core already; what is left is glue with the facts of each app. One table for the TV messages would remove about 126 lines, add about 95 and fix nothing.

- [x] Windows and macOS: going to another file of the folder or the playlist counts as loading, so a phone cannot act on a file that is still opening
- [x] Merged

## 5. Photo editor

- A common driver is not worth it: the flow, the queue and the histogram are core already, and a runner would cost about 8 lines per app to save 13, 22 and 4.

- [x] One rule in core for what a screen reader is told, used by Windows and Linux
- [x] The crop frame follows the picture through one core function; Linux reads the place directly instead of through the command queue
- [x] Merged

## 6. macOS panel bridge

- [x] Settings, statistics, information and phone remote through the bridge
- [x] Lines measured, decision on the other panels written here
- Measured (tests apart): 550 fewer lines of Swift, 700 more of Rust in the bridge. The gain is one set of rules, not less code.
- The scene is read once after an input or new rows, never per frame, like the photo editor.
- Decision: About, Shortcuts, Playlist and the gear stay in Swift. They hold 154 to 391 lines each and would cost about as many in the bridge. About, Shortcuts and the gear behave as core; the playlist has two small differences: an address shows its last path part instead of its display name, and VoiceOver reaches only the rows in sight.
- [x] Merged

## 7. 360 view

- [x] Drag, inertia and reset
- [x] Shapes of the orientation sphere
- [x] Merged

## 8. OpenGL passes

- [x] A check that needs no real machine: pixels before and after, drawn off screen in CI
- [x] Values sent to the sphere shader, one function for the three apps
- [x] Sphere and photo edit preview in core for macOS and Linux (stills stay in the apps: only about 40 lines are shared)
- [x] Merged only with that evidence; otherwise left open and reported

## 9. Hand checks

- [x] Short list of what is left to try by hand, given to the owner
