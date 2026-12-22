---
type: Agent Card
title: Shared texts, theme and generators
description: The shared translation and theme files in shared/ and the build-time generators that turn them into Rust (Windows, Linux) and Swift (macOS) tables and constants.
tags: [i18n, theme, build, generators]
status: active
source_kind: agent-written
timestamp: 2026-12-22T18:34:45+01:00
covers: []
src_hash: e3b0c44298fc
---
PURPOSE: Interface texts (ten languages) and interface values (colours, sizes, durations) exist once and reach all three apps as static, compile-time tables, so a missing translation or a wrong placeholder breaks the build instead of the UI.
ENTRY: `shared/i18n/<lang>.toml`, `shared/theme/theme.toml`, `shared/icons/material/*.svg`; generators: `shared/build/i18n_catalog.rs`, `shared/build/theme_values.rs`, `shared/build/icons.rs` (included by `windows/kit/build.rs` and `linux/build.rs` with `#[path]`), `macos/tools/gen-strings.py`, `macos/tools/gen-theme.py`, `macos/tools/gen-icons.py` (run by `macos/build.sh`)
FLOW:
1. Windows: `windows/kit/build.rs` → `i18n_catalog::load_dir(shared/i18n)`, `validate`, `generate` → `OUT_DIR/i18n.rs` (`Lang`, `Key`, `TEXT` table); `theme_values::generate(shared/theme/theme.toml, sections)` → `OUT_DIR/theme.rs` (`core/build.rs` generates the sizes alone for the controls); `icons::generate(shared/icons/material)` parses `*.svg` into absolute M/L/C/Q/Z paths inside `0..=24` and writes `OUT_DIR/icons.rs` (`Icon`, `PathOp`, `Icon::ALL`, `Icon::ops`). Installer, file types, cast and phone remote text lives in the shared catalog. Phone pairing serves these texts and the generated palette to the embedded page.
2. Linux: `linux/build.rs` loads `shared/i18n` and `linux/i18n`, asserts both hold the same language set, validates each against its own Italian file, merges them (a Linux key repeating a shared key is a build error), generates `i18n.rs`; same `theme.rs` as Windows; `icons::load_svg_icons` + `render_rust` write `OUT_DIR/icons.rs` (consumed by `linux/src/draw/icons.rs`).
3. macOS: `gen-strings.py` merges `shared/i18n` with `macos/i18n` (Mac file wins) into static Swift tables; `gen-theme.py` writes `extension Theme` constants (durations in seconds, names in lowerCamelCase); `gen-icons.py` parses `shared/icons/material/*.svg` with the rules of `icons.rs` (absolute M/L/Q/C/Z in `0..=24`, 4 decimals, arcs rejected) into `enum MaterialIcon` (case = lowerCamelCase of the file stem, `path: CGPath`, y down). `build.sh --check` runs the three `test_gen_*.py` and a trial theme and icon generation; the macOS CI and release steps run all three generators before `swift test` / the release build.
4. Apps read the generated tables at start and on language change (features/i18n, features/theme); nothing is read from disk at run time.
DATA:
- Catalogs: flat TOML tables `key = "text"`, one file per language code: de, en, es, fr, it, ja, ko, pt-BR, ru, zh-Hans. Italian (`it`) is the reference for keys and placeholders.
- Placeholders: `{lower_snake}` names; a catalog entry must use the same set as Italian. Keys are `lower_snake_case`; each becomes a `Key` variant (CamelCase), codes become `Lang` variants (`pt-BR` → `PtBr`); duplicates or reserved names fail.
- macOS keys: `mac_` prefix for Mac-only keys; an unprefixed key in `macos/i18n` must override an existing shared key (typo guard, e.g. `empty_hint` says ⌘O); a `mac_` key may not shadow a shared one.
- `theme.toml` sections (generated in this order): `colors` (RGBA floats 0-1, sRGB), `stops_white`, `stops_black` (four alphas, top to bottom), `sizes` (dip on Windows/Linux, points on macOS), `sizes_u32`, `window_ints`, `durations_ms`. Rust names are the key in upper case; Swift names are lowerCamelCase, except renames in `RENAMES` of `gen-theme.py` (`glass_light` → `glassWash`, `rim` → `rim`/`glassRim`, `shadow_pad` → `glassShadowReach`, ...).
- `shared/build/theme_pins.rs`: unit test included by the theme modules of the Windows kit and of Linux; it pins each generated constant to the literal it replaced.
CONTRACT:
- Consumers: `windows/kit` (`i18n`, `theme` modules), `linux/src/i18n`, `linux/src/theme.rs`, `macos/Sources/Lanterna/i18n`, `theme`; the macOS FFI gets the texts it assembles sentences from (worker questions and the words of `common::messages`) from Swift (`set_texts` in `macos/ffi/src/strings.rs`); `gen-strings.py` also writes `KeyNames` (the TOML key of every `Key`) so Swift can hand them over by name.
- Validation rejects: missing or extra keys vs Italian, other placeholders than Italian, U+FFFD (encoding damage), more `?` than Italian (lost non-ASCII), unknown theme section, bad key name, wrong value type, invalid SVG (missing viewBox, no initial M/m, unknown path command, coordinates outside `0..=24`).
RULES:
- Add every new text to all ten files of the right catalog in the same change; translations keep the `{placeholders}` of the Italian text unchanged.
- A value that is the same on the three apps goes in `theme.toml`; a value that differs per app stays in that app's theme file.
- Changing a shared theme value means editing `theme.toml` and `theme_pins.rs` together.
- Generated outputs are not committed (`OUT_DIR`, generated Swift).
GOTCHAS:
- Build scripts report errors by panicking with the file name; the first error stops the build.
- Linux and macOS ignore shared keys they never show (Linux marks the table `allow(dead_code)`).
- `shared/i18n` holds the Windows-only strings too, so a "shared" key may be unused on two apps.
CHANGE: new text → key in `shared/i18n/*.toml` (or `linux/i18n`, `macos/i18n` for one-platform text) in all ten languages; build the app. New theme value → `theme.toml` (+ `RENAMES` if the Swift name differs, + `theme_pins.rs`). New language → file in each catalog directory, then the language picker in each app (features/i18n). Verify: `cargo build -p lanterna-kit`, `cd linux && cargo build`, `bash macos/build.sh --check`.
SEE: features/i18n, features/theme, system/build-windows, system/build-linux, system/build-macos
