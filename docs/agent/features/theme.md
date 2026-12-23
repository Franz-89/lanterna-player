---
type: Agent Card
title: Theme
description: The single dark theme: shared theme.toml values generated into Rust and Swift constants, per-app theme files for what differs, and the pins that freeze the values.
tags: [theme, colors, build]
status: active
source_kind: agent-written
timestamp: 2026-12-23T13:11:12+01:00
covers: [shared/theme/**, shared/build/theme_values.rs, windows/kit/src/theme.rs, core/build.rs, core/src/theme.rs, core/src/theme/**, linux/src/theme.rs, macos/Sources/Lanterna/theme/**, macos/Tests/LanternaTests/theme/**, macos/tools/gen-theme.py, macos/tools/test_gen_theme.py]
src_hash: edecab1005e1
---
PURPOSE: one look on three platforms: every colour, size and duration of the interface in one place. Values that are identical on Windows, Linux and macOS live once in `shared/theme/theme.toml`; the rest stays in each app's theme file. The app has one dark theme and no theme setting.
ENTRY: `shared/theme/theme.toml`; Rust generator `theme_values::generate` (`shared/build/theme_values.rs`); Swift generator `macos/tools/gen-theme.py`; per-app theme: `windows/kit/src/theme.rs`, `linux/src/theme.rs`, `macos/Sources/Lanterna/theme/Theme.swift` and `Motion.swift`.
FLOW:
1. `core/build.rs` first checks with `theme_values::require` that `[sizes]` has every key the controls read (`REQUIRED_SIZES`; a missing section or key stops the build naming the file and the key), then calls `theme_values::generate(theme.toml)` → `OUT_DIR/theme.rs`, included by `core/src/theme.rs` (`lanterna_core::theme`), which defines `Color`. The same script turns the WGSL of the 3D model shader into GLSL and HLSL (features/model3d-view). The controls and the panels of core use the values directly; the `theme` modules of the Windows kit and of the Linux app re-export them and add what only they have.
2. `macos/build.sh` runs `gen-theme.py` → `Sources/Lanterna/Generated/ThemeValues.swift` (`extension Theme`, git-ignored), keys in lowerCamelCase, durations in seconds, `RENAMES` for keys the Mac names differently (`glass_light` → `glassWash`, `rim` → `rim` + `glassRim`, `top_shade` → `topShade`, `shadow_pad` → `glassShadowReach`, `shadow_drop` → `glassShadowDrop`).
3. Sections of `theme.toml`: `[colors]` (r, g, b, a in 0..1, sRGB), `[stops_white]`/`[stops_black]` (four alphas top to bottom, the glass look), `[sizes]` (dip on Windows/Linux, points on macOS, floats), `[sizes_u32]`, `[window_ints]`, `[durations_ms]`.
4. Tests: `core/src/theme/tests.rs` and `ThemeSharedValuesTests.swift` pin every shared constant; a deliberate change of a shared value edits the TOML and the pin together.
5. `Motion.swift` ports the animation curves of `windows/kit/src/draw/anim.rs` and plays them on a layer; core `controls::notice` has the rules of the notices (features/osd). `windows/kit/src/theme.rs` provides UI font selection, and shared bar/slider/panel/gear tokens (`bar_h`, `button_size`, `play_size`, `bar_button_gap`, `bar_icon_size`, `bar_volume_w`, `bar_knob_*`, `bar_time_pad`, `cc_underline_*`, `panel_icon_size`, `gear_*`, `volume_expand`, `volume_collapse`, `bar_tooltip_delay`).
DATA: constants keep the names they had before the move: `KEY` in Rust, `key` camelCase in Swift. The Mac-only block (window fractions, minimum content size, hairline) sits at the top of `Theme.swift`.
CONTRACT: Rust constants are named exactly as keys upper-cased (`text_dim` → `TEXT_DIM`). A key present in `theme.toml` exists in all three apps; values that differ or exist on one platform stay in that app's file (`NOTICE_WARNING_MARK = INK` in Rust).
RULES:
- Unknown section, badly written key or wrong value type fails the build (both generators).
- Sizes are device-independent: 1 dip = 1 logical px = 1 pt; apps convert with their own scale.
- Colours of warning (amber) and error (red) icons keep ≥ 3:1 contrast against the glass even over a white video.
GOTCHAS:
- Editing a shared value changes all three apps and needs the two pins updated (`core/src/theme/tests.rs`, `ThemeSharedValuesTests.swift`) and `test_gen_theme.py` if the generator changes.
- Generated Swift is git-ignored: run `macos/build.sh` (or `gen-theme.py`) before building from Xcode/SwiftPM.
- `video/src/theme.ts` (website video) is the website video's own theme; it does not read `theme.toml`.
CHANGE: new shared value → key in the right section of `theme.toml`, pin in `core/src/theme/tests.rs` and the Swift test, use it from each app; platform-only value → that app's theme file. Verify `cargo test -p lanterna-core theme`, `python3 macos/tools/test_gen_theme.py`, Swift `ThemeSharedValuesTests`.
SEE: features/i18n, features/drawing-primitives, features/panels-scaffold, system/shared-generators, features/osd
