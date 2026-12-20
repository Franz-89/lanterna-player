//! The table of keyboard shortcuts, the single source for the keys, the menus and the shortcuts panel.

use super::types::Binding;
use super::types::Command;
use super::types::KeyCode;
use super::types::Modifier;
use super::types::Modifier::{Alt, Ctrl, None as Plain, Shift};
use super::types::Topic;
use super::types::When;
use super::types::{Command as C, Topic as T};
use crate::strings::Key as Text;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_ADD, VK_APPS, VK_BACK, VK_DOWN, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_LEFT,
    VK_NEXT, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SNAPSHOT,
    VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};

const fn letter(c: char) -> VIRTUAL_KEY {
    VIRTUAL_KEY(c as u16)
}

const fn row(
    key: VIRTUAL_KEY,
    modifier: Modifier,
    command: Command,
    topic: Topic,
    text: Text,
) -> Binding {
    Binding {
        key: KeyCode::Vk(key),
        modifier,
        when: When::Always,
        command,
        topic,
        text,
    }
}

const fn row_when(
    key: VIRTUAL_KEY,
    when: When,
    command: Command,
    topic: Topic,
    text: Text,
) -> Binding {
    Binding {
        key: KeyCode::Vk(key),
        modifier: Modifier::None,
        when,
        command,
        topic,
        text,
    }
}

const fn row_char(c: char, command: Command, topic: Topic, text: Text) -> Binding {
    Binding {
        key: KeyCode::Char(c),
        modifier: Modifier::None,
        when: When::Always,
        command,
        topic,
        text,
    }
}

/// The keyboard table: the single source of `map_key`, `map_char` and the shortcuts panel.
pub static BINDINGS: &[Binding] = &[
    // Playback
    row_when(
        VK_SPACE,
        When::Unfocused,
        C::TogglePause,
        T::Playback,
        Text::ShortcutPlayPause,
    ),
    row(
        letter('K'),
        Plain,
        C::TogglePause,
        T::Playback,
        Text::ShortcutPlayPause,
    ),
    row_char('[', C::SpeedStep(-1), T::Playback, Text::ShortcutSpeedDown),
    row_char(']', C::SpeedStep(1), T::Playback, Text::ShortcutSpeedUp),
    row(
        letter('R'),
        Ctrl,
        C::CycleRepeat,
        T::Playback,
        Text::ShortcutRepeat,
    ),
    row(
        letter('B'),
        Plain,
        C::RepeatAb,
        T::Playback,
        Text::ShortcutRepeatAb,
    ),
    row(
        letter('P'),
        Ctrl,
        C::ShowPlaylist,
        T::Playback,
        Text::ShortcutPlaylist,
    ),
    row(
        letter('Z'),
        Plain,
        C::ToggleFillScreen,
        T::Video,
        Text::ShortcutFillScreen,
    ),
    row(
        VK_BACK,
        Plain,
        C::SpeedReset,
        T::Playback,
        Text::ShortcutSpeedReset,
    ),
    row(
        VK_PRIOR,
        Plain,
        C::PreviousChapter,
        T::Playback,
        Text::ShortcutPreviousChapter,
    ),
    row(
        VK_NEXT,
        Plain,
        C::NextChapter,
        T::Playback,
        Text::ShortcutNextChapter,
    ),
    row(
        letter('X'),
        Plain,
        C::SkipIntro,
        T::Playback,
        Text::ShortcutSkip,
    ),
    row(
        letter('X'),
        Shift,
        C::MarkIntro,
        T::Playback,
        Text::ShortcutMarkIntro,
    ),
    row(
        letter('T'),
        Plain,
        C::CycleSleepTimer,
        T::Playback,
        Text::ShortcutSleepTimer,
    ),
    row(
        letter('P'),
        Plain,
        C::PreviousFile,
        T::Playback,
        Text::AccPrevious,
    ),
    row(letter('N'), Plain, C::NextFile, T::Playback, Text::AccNext),
    // Seeking
    row(
        VK_LEFT,
        Plain,
        C::SeekStep(-1),
        T::Seeking,
        Text::ShortcutSeekBack,
    ),
    row(
        VK_RIGHT,
        Plain,
        C::SeekStep(1),
        T::Seeking,
        Text::ShortcutSeekForward,
    ),
    row(
        letter('J'),
        Plain,
        C::SeekSecs(-10.0),
        T::Seeking,
        Text::ShortcutBack10,
    ),
    row(
        letter('L'),
        Plain,
        C::SeekSecs(10.0),
        T::Seeking,
        Text::ShortcutForward10,
    ),
    row(
        VK_LEFT,
        Shift,
        C::FrameOrMinute(-1),
        T::Seeking,
        Text::ShortcutFrameBack,
    ),
    row(
        VK_RIGHT,
        Shift,
        C::FrameOrMinute(1),
        T::Seeking,
        Text::ShortcutFrameForward,
    ),
    // Volume and audio
    row(
        VK_UP,
        Plain,
        C::VolumeStep(1),
        T::Volume,
        Text::ShortcutVolumeUp,
    ),
    row(
        VK_DOWN,
        Plain,
        C::VolumeStep(-1),
        T::Volume,
        Text::ShortcutVolumeDown,
    ),
    row(
        letter('M'),
        Plain,
        C::ToggleMute,
        T::Volume,
        Text::ShortcutMute,
    ),
    row(
        letter('A'),
        Plain,
        C::CycleAudio,
        T::Volume,
        Text::ShortcutCycleAudio,
    ),
    row(
        letter('G'),
        Shift,
        C::AudioDelay(-50),
        T::Volume,
        Text::ShortcutAudioDelay,
    ),
    row(
        letter('H'),
        Shift,
        C::AudioDelay(50),
        T::Volume,
        Text::ShortcutAudioDelay,
    ),
    row(
        letter('D'),
        Plain,
        C::ToggleClearerDialogue,
        T::Volume,
        Text::ClearerDialogue,
    ),
    // Subtitles
    row(
        letter('S'),
        Plain,
        C::CycleSubtitles,
        T::Subtitles,
        Text::ShortcutCycleSubtitles,
    ),
    row(
        letter('G'),
        Plain,
        C::SubtitleDelay(-100),
        T::Subtitles,
        Text::ShortcutSubDelay,
    ),
    row(
        letter('H'),
        Plain,
        C::SubtitleDelay(100),
        T::Subtitles,
        Text::ShortcutSubDelay,
    ),
    // Window
    row_when(
        VK_RETURN,
        When::Unfocused,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        VK_RETURN,
        Alt,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        VK_F11,
        Plain,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        letter('F'),
        Plain,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        VK_ESCAPE,
        Plain,
        C::LeaveFullscreen,
        T::Window,
        Text::AccWindowed,
    ),
    row(
        letter('I'),
        Plain,
        C::TogglePip,
        T::Window,
        Text::PictureInPicture,
    ),
    // 360 video
    row(
        VK_LEFT,
        Ctrl,
        C::LookStep { yaw: -1, pitch: 0 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        VK_RIGHT,
        Ctrl,
        C::LookStep { yaw: 1, pitch: 0 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        VK_UP,
        Ctrl,
        C::LookStep { yaw: 0, pitch: 1 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        VK_DOWN,
        Ctrl,
        C::LookStep { yaw: 0, pitch: -1 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        VK_OEM_PLUS,
        Ctrl,
        C::ZoomView(1),
        T::View360,
        Text::ShortcutZoomIn,
    ),
    row(
        VK_ADD,
        Ctrl,
        C::ZoomView(1),
        T::View360,
        Text::ShortcutZoomIn,
    ),
    row(
        VK_OEM_MINUS,
        Ctrl,
        C::ZoomView(-1),
        T::View360,
        Text::ShortcutZoomOut,
    ),
    row(
        VK_SUBTRACT,
        Ctrl,
        C::ZoomView(-1),
        T::View360,
        Text::ShortcutZoomOut,
    ),
    row(
        letter('R'),
        Plain,
        C::ResetView,
        T::View360,
        Text::ResetView,
    ),
    // General
    row(letter('O'), Ctrl, C::OpenFile, T::General, Text::OpenFile),
    row(
        letter('L'),
        Ctrl,
        C::OpenAddress,
        T::General,
        Text::MenuAddress,
    ),
    row(
        letter('V'),
        Ctrl,
        C::PasteAddress,
        T::General,
        Text::ShortcutPasteAddress,
    ),
    row(
        letter('I'),
        Ctrl,
        C::ShowStatistics,
        T::General,
        Text::StatisticsTitle,
    ),
    row(
        letter('S'),
        Ctrl,
        C::Screenshot,
        T::General,
        Text::MenuScreenshot,
    ),
    row(
        VK_SNAPSHOT,
        Plain,
        C::Screenshot,
        T::General,
        Text::MenuScreenshot,
    ),
    row(
        VK_OEM_COMMA,
        Ctrl,
        C::OpenSettings,
        T::General,
        Text::SettingsTitle,
    ),
    row(
        VK_F1,
        Plain,
        C::ShowShortcuts,
        T::General,
        Text::ShortcutsTitle,
    ),
    row(
        VK_APPS,
        Plain,
        C::ShowMenu,
        T::General,
        Text::ShortcutContextMenu,
    ),
    row(
        VK_F10,
        Shift,
        C::ShowMenu,
        T::General,
        Text::ShortcutContextMenu,
    ),
    row(letter('Q'), Plain, C::Quit, T::General, Text::ShortcutQuit),
    row(letter('W'), Ctrl, C::Quit, T::General, Text::ShortcutQuit),
    // Keyboard focus
    row(
        VK_TAB,
        Plain,
        C::MoveFocus { backwards: false },
        T::Focus,
        Text::ShortcutMoveFocus,
    ),
    row(
        VK_TAB,
        Shift,
        C::MoveFocus { backwards: true },
        T::Focus,
        Text::ShortcutMoveFocus,
    ),
    row_when(
        VK_SPACE,
        When::Focused,
        C::ActivateFocused,
        T::Focus,
        Text::ShortcutActivate,
    ),
    row_when(
        VK_RETURN,
        When::Focused,
        C::ActivateFocused,
        T::Focus,
        Text::ShortcutActivate,
    ),
];
