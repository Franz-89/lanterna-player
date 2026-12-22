---
type: Agent Card
title: Theme
description: The single dark theme: shared theme.toml values generated into Rust and Swift constants, per-app theme files for what differs, and the pins that freeze the values.
tags: [theme, colors, build]
status: active
source_kind: agent-written
timestamp: 2026-12-22T23:14:56+01:00
covers: [shared/theme/**, shared/build/theme_values.rs, shared/build/theme_pins.rs, windows/kit/src/theme.rs, windows/kit/src/theme/**, linux/src/theme.rs, macos/Sources/Lanterna/theme/**, macos/Tests/LanternaTests/theme/**, macos/tools/gen-theme.py, macos/tools/test_gen_theme.py]
src_hash: a251b293c817
---
PURPOSE: one look on three platforms: every colour, size and duration of the interface in one place. Values that are identical on Windows, Linux and macOS live once in `shared/theme/theme.toml`; the rest stays in each app's theme file. The app has one dark theme and no theme setting.
ENTRY: `shared/theme/theme.toml`; Rust generator `theme_values::generate` (`shared/build/theme_values.rs`); Swift generator `macos/tools/gen-theme.py`; per-app theme: `windows/kit/src/theme.rs`, `linux/src/theme.rs`, `macos/Sources/Lanterna/theme/Theme.swift` and `Motion.swift`.
FLOW:
1. `windows/kit/build.rs` and `linux/build.rs` call `theme_values::generate(theme.toml, SECTIONS)` → `OUT_DIR/theme.rs`; each app's `theme` module `include!`s it, defining `Color` (`Color::rgba`) itself. `core/build.rs` takes only `[sizes]` → `controls::sizes`, for the layout of the controls. It first checks, with `theme_values::require`, that `[sizes]` has every key the controls read (`REQUIRED_SIZES` in core/build.rs); a missing section or key stops the build naming the file and the key.
2. `macos/build.sh` runs `gen-theme.py` → `Sources/Lanterna/Generated/ThemeValues.swift` (`extension Theme`, git-ignored), keys in lowerCamelCase, durations in seconds, `RENAMES` for keys the Mac names differently (`glass_light` → `glassWash`, `rim` → `rim` + `glassRim`, `top_shade` → `topShade`, `shadow_pad` → `glassShadowReach`, `shadow_drop` → `glassShadowDrop`).
3. Sections of `theme.toml`: `[colors]` (r, g, b, a in 0..1, sRGB), `[stops_white]`/`[stops_black]` (four alphas top to bottom, the glass look), `[sizes]` (dip on Windows/Linux, points on macOS, floats), `[sizes_u32]`, `[window_ints]`, `[durations_ms]`.
4. Tests: `shared/build/theme_pins.rs` (included as `shared_values` by the Windows and Linux theme modules) and `ThemeSharedValuesTests.swift` pin every shared constant to the literal it replaced; a deliberate change of a shared value edits the TOML and the pin together.
5. `Motion.swift` ports the animation curves of `windows/kit/src/draw/anim.rs` and plays them on a layer; `windows/kit/src/theme/notice.rs` gives notice severity (Info, Warning, Error) its icon, room and display time, and the pill height of a notice wrapped onto up to 3 lines. `windows/kit/src/theme.rs` provides UI font selection, and shared bar/slider/panel/gear tokens (`bar_h`, `button_size`, `play_size`, `bar_button_gap`, `bar_icon_size`, `bar_volume_w`, `bar_knob_*`, `bar_time_pad`, `cc_underline_*`, `panel_icon_size`, `gear_*`, `volume_expand`, `volume_collapse`, `bar_tooltip_delay`).
DATA: constants keep the names they had before the move: `KEY` in Rust, `key` camelCase in Swift. The Mac-only block (window fractions, minimum content size, hairline) sits at the top of `Theme.swift`.
CONTRACT: Rust constants are named exactly as keys upper-cased (`text_dim` → `TEXT_DIM`). A key present in `theme.toml` exists in all three apps; values that differ or exist on one platform stay in that app's file (`NOTICE_WARNING_MARK = INK` in Rust).
RULES:
- Unknown section, badly written key or wrong value type fails the build (both generators).
- Sizes are device-independent: 1 dip = 1 logical px = 1 pt; apps convert with their own scale.
- Colours of warning (amber) and error (red) icons keep ≥ 3:1 contrast against the glass even over a white video.
GOTCHAS:
- Editing a shared value changes all three apps and needs the two pins updated (`theme_pins.rs`, `ThemeSharedValuesTests.swift`) and `test_gen_theme.py` if the generator changes.
- Generated Swift is git-ignored: run `macos/build.sh` (or `gen-theme.py`) before building from Xcode/SwiftPM.
- `video/src/theme.ts` (website video) is the website video's own theme; it does not read `theme.toml`.
CHANGE: new shared value → key in the right section of `theme.toml`, pin in `theme_pins.rs` and the Swift test, use it from each app; platform-only value → that app's theme file. Verify `cargo test` (pins) in `windows/` and `linux/`, `python3 macos/tools/test_gen_theme.py`, Swift `ThemeSharedValuesTests`.
SEE: features/i18n, features/drawing-primitives, features/panels-scaffold, system/shared-generators, features/osd
