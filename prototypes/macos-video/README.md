# macos-video (throwaway prototype)

Measures two ways of showing libmpv video in an AppKit window, to choose one for the macOS app (plan step 4.0).
It calls Homebrew's libmpv directly (`/opt/homebrew/lib/libmpv.2.dylib`, mpv 0.42); it does not use the Rust core.
Not production code.

## Build and run

    swift build -c release
    .build/release/macos-video <file> --mode wid|render [--measure] [--fullscreen-test] [--resize-test] \
        [--input-test] [--capture-dir DIR] [--mpv key=value]
    tools/measure.sh          # startup table: first run (empty shader cache) and median of 7 warm runs per mode and sample

Shader cache: `~/Library/Caches/lanterna-proto/<mode>`. `--measure` prints `LANTERNA_TIMING {...}` (ms since process
start, from the kernel `p_starttime`) and appends it to `timings.log` (override with `LANTERNA_TIMINGS_LOG`).

## Modes

- `wid`: hands the view pointer to mpv as `wid` with `vo=gpu-next`, `gpu-context=macvk`. **mpv 0.42 on macOS ignores
  `wid` and opens its own top-level window** (`<file> - mpv`); nothing is embedded in our view (it gets no subview or
  sublayer). Same with `gpu-context=cocoa`. The `wid` numbers therefore measure a separate mpv window.
- `render`: libmpv render API (`vo=libmpv`, OpenGL) drawing into a `CAOpenGLLayer` that owns the render context.
  OpenGL and `CAOpenGLLayer` are deprecated (build warnings; define `GL_SILENCE_DEPRECATION` to silence them).
  mpv logs one `INVALID_FRAMEBUFFER_OPERATION` while creating its first texture; video renders correctly anyway.

Both modes show a blurred `NSVisualEffectView` bar (HUD material, within window) above the video.

## Timing definitions

- window: right after `makeKeyAndOrderFront` (not proof the compositor drew it).
- loaded: `MPV_EVENT_FILE_LOADED`.
- first frame, `wid`: first `MPV_EVENT_PLAYBACK_RESTART` after the file loaded (what the Windows app uses).
- first frame, `render`: first `mpv_render_context_render` whose `mpv_render_context_update` reported a new frame,
  after `glFlush`, with the file loaded. `PLAYBACK_RESTART` is not used there because it can precede the first draw.

## Test flags

`--capture-dir` takes `screencapture -l <window id>` shots (needs screen recording permission) and prints mpv
properties; `--resize-test` animates the window size for 2 s; `--fullscreen-test` toggles native fullscreen in and out;
`--input-test` reports which view gets a click and a key. Posting real events needs the Accessibility permission,
so it also sends events through `NSWindow.sendEvent`.
