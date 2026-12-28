//! Swift bridge for `lanterna-core`, generated with UniFFI (proc-macro style, no UDL).
//!
//! The types below are *mirror types*: plain copies of the core's data with `From` conversions
//! in both directions, so the core stays free of UniFFI. Paths cross the boundary as `String`.
//!
//! Swift-facing API (names are the Swift names):
//!
//! - Records and enums: `PlaybackState`, `MediaInfo`, `MediaKind`, `ImageFormat`, `ImageDetails`,
//!   `ImagePoint`, `ImageViewState`, `MediaProfile`, `KeyScope`, `KeepAwake`, `WindowLayout`, `BarSet`, `Renderer`, `Artwork`, `SessionKind`,
//!   `ResumePolicy`, `KindFormats`, `MenuState`, `MenuFacts`,
//!   `MenuAvailability`, `MenuEntry`, `MenuAction`, `GearRow`, `Command`, `CommandSituation`, `ShortcutKey`, `KeyMods`, `KeyChord`, `Track`, `TrackKind`, `Chapter`, `EndReason`,
//!   `SeekPrecision`, `Settings`, `SubtitleMode`, `WindowSize`, `WindowGeometry`, `Dirs`, `MpvOption`, and for 360
//!   video `Projection`, `ProjectionKind`, `StereoLayout`, `ProjectionSource`, `ProjectionOverride`,
//!   `ViewState`, and for two-lens cameras `DualFisheye`, `FisheyeLens`.
//! - Error: `LanternaError` (thrown by every fallible call).
//! - Object `Player`: `Player(libmpvPath:dataDir:renderApi:mpvOptions:settings:listener:cacheDir:)` plus every
//!   core command (`open`, `togglePause`, `seekAbsolute`, ..., `shutdown`) and the render methods
//!   (`attachGlRenderer`, `renderFrame`, `reportSwap`, `detachRenderer`).
//! - Object `ThumbnailGenerator`: `ThumbnailGenerator(libmpvPath:cacheDir:)`, `thumbnailAt(path:secs:)`, `coverArt(path:)`.
//! - 3D models: `ModelDetails`, `ModelFormat`, `ModelWarning`, `ModelLayer`, `ModelViewState`, `ModelFrame`, `DepthRange`, and the object
//!   `ModelRenderer`: `ModelRenderer(host:)` (context current), `draw(player:fbo:width:height:now:)` draws the open 3D
//!   model into a framebuffer, `clearScene()`, `release()`.
//! - The photo editor: `Player.beginPhotoEdit()` gives a `BegunEdit`, from which the object `PhotoEditor` makes its panel
//!   (`view()`, the pointer, the keys, `runRequests()`, `takeNews()`).
//! - The OpenGL passes of core over mpv's picture, on the context that is current: `SphereGlPass(host:)` (the 360
//!   sphere: `prepare`, `draw`, `release`) and `EditGlPass()` (the photo edit preview: `prepare(host:player:...)`,
//!   `draw`, `release`), with `GlOffscreen`; `glCheckSpheres()`, `glCheckEdits()`, `glCheckCells()` and
//!   `EditGlPass.prepareCheck(...)` are for the tests.
//! - File conversion: the object `Converter(libmpvPath:ffmpegPath:cacheDir:settings:host:)`, the session and the model
//!   of its panel (`scene()`, the pointer, the keys, `poll()`, `keep(settings:)`); `convertInputFormats()`.
//! - The panels that list rows (settings, statistics, picture information, phone remote): the object `PanelBridge`
//!   (`PanelBridge.settings(...)`, `scene()`, the pointer, the keys, `set*`) and `settingsAfterChoice(settings:row:index:)`.
//! - Callback interfaces implemented in Swift: `PlayerListener`, `RenderHost`, `PhotoEditorHost`, `ConvertHost` and `PanelHost`.
//! - Free functions: `loadSettings(dir:language:)`, `saveSettings(settings:dir:)`, `defaultDirs()`, `osLanguage()`,
//!   `initialView(projection:)`, `videoExtensions()`, `audioExtensions()`, `imageExtensions()`, `mediaKindOfPath(path:)`,
//!   `mediaKinds()`, `openableFormats()`, `barMode(bar:framed:)`, `barLayout(params:volumeOpen:)`, `barControls(facts:)`,
//!   `nowPlayingControls(facts:)`, `nowPlayingArt(profile:duration:hasPictureSize:isAddress:previewAllowed:)`, `nowPlayingTag(tag:)`,
//!   `nowPlayingTitle(mediaTitle:path:)` and the object `NowPlayingTimeline`, `mediaProfile(kind:duration:image:)`, `defaultMediaProfile()`, `keyScopeForState(hasMedia:profile:)`,
//!   `keepAwake(hasMedia:profile:paused:eofReached:slideshow:)`,
//!   `commandForKey(key:mods:scope:)`, `resolveCommand(command:situation:)`,
//!   `menuBarChord(command:)`, `shortcutGroups(modelOpen:)`, `contextMenuEntries(state:)`, `menuPartEntries(part:state:)`,
//!   `menuAvailability(facts:)`, `gearContent(page:state:)`,
//!   `isMediaFile(path:)`, `insta360TwinOf(path:)`, `nextTrackId(ids:current:allowOff:)`, `preferredLanguages()`,
//!   `preferredLanguageOptions(current:)`, `applyPreferredLanguage(list:index:)`, `screenshotFileName(title:fallback:timestamp:)`.
//! - The command line: `runCommand(args:libmpv:ffmpeg:bundle:)`.

mod about;
mod address;
mod audio_width;
mod bar;
mod chapters;
mod cli;
mod controls;
mod convert;
mod error;
mod functions;
mod gl_pass;
mod image_rules;
mod input;
mod intro;
mod listener;
mod logging;
mod look;
mod media;
mod menu;
mod messages;
mod mirror;
mod model;
mod model_render;
mod now_playing;
mod panel_bridge;
mod panel_rows;
mod phone_remote;
mod photo_edit;
mod playback;
mod player;
mod recent;
mod recent_tracking;
mod series;
mod settings;
mod start_screen;
mod still;
mod sync;
mod thumbnail;
mod ui_language;
mod view360;
mod window_fit;
mod window_frames;
mod window_rules;

pub mod cast;
mod speech;
mod speech_ctl;
mod strings;
mod subtitles;
mod transcript;

pub use about::*;
pub use address::*;
pub use audio_width::*;
pub use bar::*;
pub use cast::*;
pub use cli::*;
pub use controls::*;
pub use convert::*;
pub use error::*;
pub use functions::*;
pub use gl_pass::*;
pub use image_rules::*;
pub use input::*;
pub use intro::*;
pub use listener::*;
pub use logging::*;
pub use media::*;
pub use menu::*;
pub use messages::*;
pub use model::*;
pub use model_render::*;
pub use now_playing::*;
pub use panel_bridge::*;
pub use phone_remote::*;
pub use photo_edit::*;
pub use playback::*;
pub use player::*;
pub use recent::*;
pub use recent_tracking::*;
pub use series::*;
pub use settings::*;
pub use speech_ctl::*;
pub use start_screen::*;
pub use still::*;
pub use subtitles::*;
pub use thumbnail::*;
pub use ui_language::*;
pub use view360::*;
pub use window_fit::*;
pub use window_rules::*;

uniffi::setup_scaffolding!();
