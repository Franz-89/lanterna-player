//! The keyboard table of the three apps.

use super::Command as C;
use super::Topic as T;
use super::{Chord, Command, Key as K, Mods, Platform};
use crate::media::profile::KeyScope;
use crate::media::profile::KeyScope::{Any, Image, Model, Timed};
use crate::model3d::ModelLayer;
use crate::settings::choices::{DELAY_STEP_AUDIO_MS, DELAY_STEP_SUB_MS};

/// The heading a row is listed under in the shortcuts panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Playback,
    Seeking,
    Volume,
    Subtitles,
    Window,
    Video,
    View360,
    Images,
    Models,
    General,
    Focus,
}

impl Topic {
    /// Display order of the panel.
    pub const ALL: [Topic; 11] = [
        Topic::Playback,
        Topic::Seeking,
        Topic::Volume,
        Topic::Subtitles,
        Topic::Window,
        Topic::Video,
        Topic::View360,
        Topic::Images,
        Topic::Models,
        Topic::General,
        Topic::Focus,
    ];

    /// The name of the heading in the translation files.
    pub const fn title_id(self) -> &'static str {
        match self {
            Topic::Playback => "menu_playback",
            Topic::Seeking => "shortcuts_seeking",
            Topic::Volume => "shortcuts_volume",
            Topic::Subtitles => "menu_subtitles",
            Topic::Window => "shortcuts_window",
            Topic::Video => "menu_video",
            Topic::View360 => "menu_360",
            Topic::Images => "image_files",
            Topic::Models => "model_files",
            Topic::General => "shortcuts_general",
            Topic::Focus => "shortcuts_focus",
        }
    }
}

/// A condition on the keyboard focus ring over the controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Always,
    /// Only while a control has the keyboard focus.
    Focused,
    /// Only while no control has the keyboard focus.
    Unfocused,
}

impl When {
    pub const fn holds(self, focus_active: bool) -> bool {
        match self {
            When::Always => true,
            When::Focused => focus_active,
            When::Unfocused => !focus_active,
        }
    }
}

/// The platforms a row exists on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platforms {
    pub windows: bool,
    pub macos: bool,
    pub linux: bool,
}

impl Platforms {
    pub const fn has(self, platform: Platform) -> bool {
        match platform {
            Platform::Windows => self.windows,
            Platform::MacOs => self.macos,
            Platform::Linux => self.linux,
        }
    }
}

/// Who acts on the key on macOS, where the menu bar reads the keys before the window does. On Windows and
/// Linux it is always the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacOwner {
    /// The window; the menu bar does not show the key.
    Window,
    /// The menu bar, as the key equivalent of the item of the command.
    MenuBar,
    /// The menu bar, and the window when the item leaves the key alone (it is off for a picture, say).
    MenuBarAndWindow,
    /// The keyboard focus over the bottom bar.
    Controls,
    /// The app menu of the system (Quit).
    System,
}

/// One row of the keyboard table.
#[derive(Debug, Clone, Copy)]
pub struct Row {
    pub chord: Chord,
    pub when: When,
    /// The media mode the key acts in: the same key can serve video and pictures.
    pub scope: KeyScope,
    pub command: Command,
    pub topic: Topic,
    /// What the key does: the name of the text in the translation files. Rows of a topic with the same text
    /// share a line of the shortcuts panel.
    pub text: &'static str,
    pub platforms: Platforms,
    pub mac: MacOwner,
    /// Shown in the shortcuts panel. Off for a second way to type a key that is already there.
    pub listed: bool,
}

impl Row {
    const fn when(mut self, when: When) -> Row {
        self.when = when;
        self
    }

    const fn on(mut self, platforms: Platforms) -> Row {
        self.platforms = platforms;
        self
    }

    const fn mac(mut self, owner: MacOwner) -> Row {
        self.mac = owner;
        self
    }

    const fn unlisted(mut self) -> Row {
        self.listed = false;
        self
    }

    /// Whether the key handler of the window acts on the row on `platform`.
    pub fn is_for_window(&self, platform: Platform) -> bool {
        self.platforms.has(platform)
            && (platform != Platform::MacOs
                || matches!(self.mac, MacOwner::Window | MacOwner::MenuBarAndWindow))
    }

    /// Whether the menu bar of the Mac shows the key and acts on it.
    pub fn is_for_menu_bar(&self) -> bool {
        self.platforms.macos && matches!(self.mac, MacOwner::MenuBar | MacOwner::MenuBarAndWindow)
    }
}

const fn row(
    key: K,
    mods: Mods,
    scope: KeyScope,
    command: Command,
    topic: Topic,
    text: &'static str,
) -> Row {
    Row {
        chord: Chord { mods, key },
        when: When::Always,
        scope,
        command,
        topic,
        text,
        platforms: ALL,
        mac: MacOwner::Window,
        listed: true,
    }
}

const NONE: Mods = Mods {
    primary: false,
    control: false,
    shift: false,
    alt: false,
};
const PRIMARY: Mods = Mods {
    primary: true,
    ..NONE
};
const SHIFT: Mods = Mods {
    shift: true,
    ..NONE
};
const ALT: Mods = Mods { alt: true, ..NONE };
const CONTROL: Mods = Mods {
    control: true,
    ..NONE
};
const PRIMARY_SHIFT: Mods = Mods {
    shift: true,
    ..PRIMARY
};
const PRIMARY_CONTROL: Mods = Mods {
    control: true,
    ..PRIMARY
};

const ALL: Platforms = Platforms {
    windows: true,
    macos: true,
    linux: true,
};
const PC: Platforms = Platforms {
    macos: false,
    ..ALL
};
const MAC: Platforms = Platforms {
    windows: false,
    macos: true,
    linux: false,
};
const LINUX: Platforms = Platforms {
    windows: false,
    macos: false,
    linux: true,
};

const MENU: MacOwner = MacOwner::MenuBar;
const MENU_AND_WINDOW: MacOwner = MacOwner::MenuBarAndWindow;
const CONTROLS: MacOwner = MacOwner::Controls;

const LEFT: C = C::LookStep { yaw: -1, pitch: 0 };
const RIGHT: C = C::LookStep { yaw: 1, pitch: 0 };
const UP: C = C::LookStep { yaw: 0, pitch: 1 };
const DOWN: C = C::LookStep { yaw: 0, pitch: -1 };

const FORWARDS: C = C::MoveFocus { backwards: false };
const BACKWARDS: C = C::MoveFocus { backwards: true };

/// The keyboard table: the only place a key is given a meaning. The order is the order of the shortcuts
/// panel, and the first of several keys of a command is the one a menu names.
///
/// `PC` rows are the ones macOS keeps for something else: Control and the arrows change Spaces there, a bare
/// Q or Print means nothing, and full screen is Control+Command+F. The `LINUX` rows are the keys GNOME
/// gives to quitting and to the shortcuts window.
#[rustfmt::skip]
pub static ROWS: &[Row] = &[
    row(K::Space, NONE, Timed, C::TogglePause, T::Playback, "shortcut_play_pause").when(When::Unfocused).mac(MENU),
    row(K::Char('k'), NONE, Any, C::TogglePause, T::Playback, "shortcut_play_pause"),
    row(K::Char('['), NONE, Timed, C::SpeedStep(-1), T::Playback, "shortcut_speed_down").mac(MENU),
    row(K::Char('<'), NONE, Timed, C::SpeedStep(-1), T::Playback, "shortcut_speed_down"),
    row(K::Char(']'), NONE, Timed, C::SpeedStep(1), T::Playback, "shortcut_speed_up").mac(MENU),
    row(K::Char('>'), NONE, Timed, C::SpeedStep(1), T::Playback, "shortcut_speed_up"),
    // The Mac names `<` and `>` by the character without Shift on some layouts.
    row(K::Char(','), SHIFT, Timed, C::SpeedStep(-1), T::Playback, "shortcut_speed_down").on(MAC).unlisted(),
    row(K::Char('.'), SHIFT, Timed, C::SpeedStep(1), T::Playback, "shortcut_speed_up").on(MAC).unlisted(),
    row(K::Char('r'), PRIMARY, Any, C::CycleRepeat, T::Playback, "shortcut_repeat").mac(MENU),
    row(K::Char('b'), NONE, Timed, C::RepeatAb, T::Playback, "shortcut_repeat_ab").mac(MENU_AND_WINDOW),
    row(K::Char('p'), PRIMARY, Any, C::ShowPlaylist, T::Playback, "shortcut_playlist").mac(MENU),
    row(K::Char('z'), NONE, Timed, C::ToggleFillScreen, T::Video, "shortcut_fill_screen").mac(MENU_AND_WINDOW),
    row(K::Backspace, NONE, Timed, C::SpeedReset, T::Playback, "shortcut_speed_reset").mac(MENU),
    row(K::PageUp, NONE, Timed, C::PreviousChapter, T::Playback, "shortcut_previous_chapter").mac(MENU),
    row(K::PageDown, NONE, Timed, C::NextChapter, T::Playback, "shortcut_next_chapter").mac(MENU),
    row(K::Char('x'), NONE, Timed, C::SkipIntro, T::Playback, "shortcut_skip"),
    row(K::Char('x'), SHIFT, Timed, C::MarkIntro, T::Playback, "shortcut_mark_intro"),
    row(K::Char('t'), NONE, Timed, C::CycleSleepTimer, T::Playback, "shortcut_sleep_timer"),
    row(K::Char('p'), NONE, Any, C::PreviousFile, T::Playback, "acc_previous"),
    row(K::Char('n'), NONE, Any, C::NextFile, T::Playback, "acc_next"),

    row(K::Left, NONE, Timed, C::SeekStep(-1), T::Seeking, "shortcut_seek_back").mac(MENU_AND_WINDOW),
    row(K::Right, NONE, Timed, C::SeekStep(1), T::Seeking, "shortcut_seek_forward").mac(MENU_AND_WINDOW),
    row(K::Char('j'), NONE, Timed, C::SeekSecs(-10.0), T::Seeking, "shortcut_back_10"),
    row(K::Char('l'), NONE, Timed, C::SeekSecs(10.0), T::Seeking, "shortcut_forward_10"),
    row(K::Left, SHIFT, Any, C::FrameOrMinute(-1), T::Seeking, "shortcut_frame_back"),
    row(K::Right, SHIFT, Any, C::FrameOrMinute(1), T::Seeking, "shortcut_frame_forward"),
    row(K::Char(','), NONE, Any, C::FrameStep(-1), T::Seeking, "shortcut_frame_step_back"),
    row(K::Char('.'), NONE, Any, C::FrameStep(1), T::Seeking, "shortcut_frame_step_forward"),
    row(K::Char('0'), NONE, Timed, C::SeekPercent(0), T::Seeking, "shortcut_seek_percent"),
    row(K::Char('1'), NONE, Timed, C::SeekPercent(1), T::Seeking, "shortcut_seek_percent"),
    row(K::Char('2'), NONE, Timed, C::SeekPercent(2), T::Seeking, "shortcut_seek_percent"),
    row(K::Char('3'), NONE, Timed, C::SeekPercent(3), T::Seeking, "shortcut_seek_percent"),
    row(K::Char('4'), NONE, Timed, C::SeekPercent(4), T::Seeking, "shortcut_seek_percent"),
    row(K::Char('5'), NONE, Timed, C::SeekPercent(5), T::Seeking, "shortcut_seek_percent"),
    row(K::Char('6'), NONE, Timed, C::SeekPercent(6), T::Seeking, "shortcut_seek_percent"),
    row(K::Char('7'), NONE, Timed, C::SeekPercent(7), T::Seeking, "shortcut_seek_percent"),
    row(K::Char('8'), NONE, Timed, C::SeekPercent(8), T::Seeking, "shortcut_seek_percent"),
    row(K::Char('9'), NONE, Timed, C::SeekPercent(9), T::Seeking, "shortcut_seek_percent"),

    row(K::Up, NONE, Timed, C::VolumeStep(1), T::Volume, "shortcut_volume_up").mac(MENU_AND_WINDOW),
    row(K::Down, NONE, Timed, C::VolumeStep(-1), T::Volume, "shortcut_volume_down").mac(MENU_AND_WINDOW),
    row(K::Char('m'), NONE, Timed, C::ToggleMute, T::Volume, "shortcut_mute"),
    row(K::Char('a'), NONE, Timed, C::CycleAudio, T::Volume, "shortcut_cycle_audio"),
    row(K::Char('g'), SHIFT, Timed, C::AudioDelay(-DELAY_STEP_AUDIO_MS), T::Volume, "shortcut_audio_delay"),
    row(K::Char('h'), SHIFT, Timed, C::AudioDelay(DELAY_STEP_AUDIO_MS), T::Volume, "shortcut_audio_delay"),
    row(K::Char('d'), NONE, Timed, C::ToggleClearerDialogue, T::Volume, "clearer_dialogue"),

    row(K::Char('c'), NONE, Timed, C::ToggleSubtitles, T::Subtitles, "shortcut_toggle_subtitles"),
    row(K::Char('s'), NONE, Timed, C::CycleSubtitles, T::Subtitles, "shortcut_cycle_subtitles"),
    row(K::Char('g'), NONE, Timed, C::SubtitleDelay(-DELAY_STEP_SUB_MS), T::Subtitles, "shortcut_sub_delay"),
    row(K::Char('h'), NONE, Timed, C::SubtitleDelay(DELAY_STEP_SUB_MS), T::Subtitles, "shortcut_sub_delay"),

    row(K::Enter, NONE, Any, C::ToggleFullscreen, T::Window, "acc_fullscreen").when(When::Unfocused),
    row(K::Enter, ALT, Any, C::ToggleFullscreen, T::Window, "acc_fullscreen").on(PC),
    row(K::F(11), NONE, Any, C::ToggleFullscreen, T::Window, "acc_fullscreen").on(PC),
    row(K::Char('f'), PRIMARY_CONTROL, Any, C::ToggleFullscreen, T::Window, "acc_fullscreen").on(MAC).mac(MENU),
    row(K::Char('f'), NONE, Any, C::ToggleFullscreen, T::Window, "acc_fullscreen"),
    row(K::Escape, NONE, Any, C::LeaveFullscreen, T::Window, "acc_windowed"),
    row(K::Char('i'), NONE, Timed, C::TogglePip, T::Window, "picture_in_picture").mac(MENU_AND_WINDOW),

    // The look keys are free in every scope, so a picture shown as a sphere has them too. Its zoom and
    // reset keys are the ones of pictures (`Command::resolve`).
    row(K::Left, PRIMARY, Any, LEFT, T::View360, "shortcut_look").on(PC),
    row(K::Right, PRIMARY, Any, RIGHT, T::View360, "shortcut_look").on(PC),
    row(K::Up, PRIMARY, Any, UP, T::View360, "shortcut_look").on(PC),
    row(K::Down, PRIMARY, Any, DOWN, T::View360, "shortcut_look").on(PC),
    row(K::Left, ALT, Any, LEFT, T::View360, "shortcut_look").on(MAC),
    row(K::Right, ALT, Any, RIGHT, T::View360, "shortcut_look").on(MAC),
    row(K::Up, ALT, Any, UP, T::View360, "shortcut_look").on(MAC),
    row(K::Down, ALT, Any, DOWN, T::View360, "shortcut_look").on(MAC),
    row(K::Char('+'), PRIMARY, Timed, C::ZoomView(1), T::View360, "shortcut_zoom_in"),
    row(K::Char('-'), PRIMARY, Timed, C::ZoomView(-1), T::View360, "shortcut_zoom_out"),
    row(K::Char('r'), NONE, Timed, C::ResetView, T::View360, "reset_view").mac(MENU_AND_WINDOW),

    row(K::Left, NONE, Image, C::PreviousFile, T::Images, "acc_previous"),
    row(K::Right, NONE, Image, C::NextFile, T::Images, "acc_next"),
    row(K::Space, NONE, Image, C::ToggleSlideshow, T::Images, "shortcut_slideshow").when(When::Unfocused),
    row(K::Char('z'), NONE, Image, C::ImageToggleActualSize, T::Images, "shortcut_zoom_toggle"),
    row(K::Char('i'), NONE, Image, C::ShowImageInfo, T::Images, "shortcut_image_info"),
    row(K::Char('e'), NONE, Image, C::EditPicture, T::Images, "edit_picture"),
    row(K::Char('l'), NONE, Image, C::ToggleMotion, T::Images, "shortcut_motion"),
    row(K::Char('+'), PRIMARY, Image, C::ImageZoom(1), T::Images, "shortcut_zoom_in"),
    row(K::Char('+'), NONE, Image, C::ImageZoom(1), T::Images, "shortcut_zoom_in"),
    row(K::Char('-'), PRIMARY, Image, C::ImageZoom(-1), T::Images, "shortcut_zoom_out"),
    row(K::Char('-'), NONE, Image, C::ImageZoom(-1), T::Images, "shortcut_zoom_out"),
    row(K::Char('0'), PRIMARY, Image, C::ImageResetView, T::Images, "shortcut_zoom_fit"),
    row(K::Char('r'), NONE, Image, C::RotateStep(1), T::Images, "rotate_clockwise"),
    row(K::Char('r'), SHIFT, Image, C::RotateStep(-1), T::Images, "rotate_counterclockwise"),

    // The look keys turn a model too: the panel lists them here while one is open.
    row(K::Left, NONE, Model, C::PreviousFile, T::Models, "acc_previous"),
    row(K::Right, NONE, Model, C::NextFile, T::Models, "acc_next"),
    row(K::Space, NONE, Model, C::ToggleTurntable, T::Models, "model_auto_rotate").when(When::Unfocused),
    row(K::Char('i'), NONE, Model, C::ShowImageInfo, T::Models, "image_info"),
    row(K::Char('w'), NONE, Model, C::ToggleWireframe, T::Models, "model_wireframe"),
    row(K::Char('1'), NONE, Model, C::ToggleModelLayer(ModelLayer::Color), T::Models, "model_layer_color"),
    row(K::Char('2'), NONE, Model, C::ToggleModelLayer(ModelLayer::Relief), T::Models, "model_layer_relief"),
    row(K::Char('3'), NONE, Model, C::ToggleModelLayer(ModelLayer::Metal), T::Models, "model_layer_metal"),
    row(K::Char('4'), NONE, Model, C::ToggleModelLayer(ModelLayer::Glow), T::Models, "model_layer_glow"),
    row(K::Char('5'), NONE, Model, C::ToggleModelLayer(ModelLayer::Shadows), T::Models, "model_layer_shadows"),
    row(K::Char('+'), PRIMARY, Model, C::ModelZoom(1), T::Models, "shortcut_zoom_in"),
    row(K::Char('+'), NONE, Model, C::ModelZoom(1), T::Models, "shortcut_zoom_in"),
    row(K::Char('-'), PRIMARY, Model, C::ModelZoom(-1), T::Models, "shortcut_zoom_out"),
    row(K::Char('-'), NONE, Model, C::ModelZoom(-1), T::Models, "shortcut_zoom_out"),
    row(K::Char('0'), PRIMARY, Model, C::ModelResetView, T::Models, "reset_view"),

    row(K::Char('o'), PRIMARY, Any, C::OpenFile, T::General, "open_file").mac(MENU),
    row(K::Char('l'), PRIMARY, Any, C::OpenAddress, T::General, "menu_address").mac(MENU),
    row(K::Char('v'), PRIMARY, Any, C::PasteAddress, T::General, "shortcut_paste_address"),
    row(K::Char('i'), PRIMARY, Any, C::ShowStatistics, T::General, "statistics_title").mac(MENU),
    row(K::Char('s'), PRIMARY, Any, C::Screenshot, T::General, "menu_screenshot").on(PC),
    row(K::Char('s'), PRIMARY_SHIFT, Any, C::Screenshot, T::General, "menu_screenshot").on(MAC).mac(MENU),
    row(K::Print, NONE, Any, C::Screenshot, T::General, "menu_screenshot").on(PC),
    row(K::Char(','), PRIMARY, Any, C::OpenSettings, T::General, "settings_title").mac(MENU),
    row(K::F(1), NONE, Any, C::ShowShortcuts, T::General, "shortcuts_title").mac(MENU),
    row(K::Char('?'), PRIMARY, Any, C::ShowShortcuts, T::General, "shortcuts_title").on(LINUX),
    row(K::Menu, NONE, Any, C::ShowMenu, T::General, "shortcut_context_menu"),
    row(K::F(10), SHIFT, Any, C::ShowMenu, T::General, "shortcut_context_menu"),
    // The key of the system for the context menu from macOS 15 on; here for the versions before it.
    row(K::Enter, CONTROL, Any, C::ShowMenu, T::General, "shortcut_context_menu").on(MAC),
    row(K::Char('w'), PRIMARY, Any, C::CloseWindow, T::General, "mac_close").on(MAC).mac(MENU),
    row(K::Char('q'), NONE, Any, C::Quit, T::General, "shortcut_quit").on(PC),
    row(K::Char('q'), PRIMARY, Any, C::Quit, T::General, "shortcut_quit").on(LINUX),
    row(K::Char('q'), PRIMARY, Any, C::Quit, T::General, "shortcut_quit").on(MAC).mac(MacOwner::System),
    row(K::Char('w'), PRIMARY, Any, C::Quit, T::General, "shortcut_quit").on(PC),

    row(K::Tab, NONE, Any, FORWARDS, T::Focus, "shortcut_move_focus").mac(CONTROLS),
    row(K::Tab, SHIFT, Any, BACKWARDS, T::Focus, "shortcut_move_focus").mac(CONTROLS),
    row(K::Space, NONE, Any, C::ActivateFocused, T::Focus, "shortcut_activate").when(When::Focused).mac(CONTROLS),
    row(K::Enter, NONE, Any, C::ActivateFocused, T::Focus, "shortcut_activate").when(When::Focused).mac(CONTROLS),
];
