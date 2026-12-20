//! Layout in dip, keyboard rules and button labels of the confirmation dialog (pure).

use crate::dialogs::Buttons;
use lanterna_kit::strings::Key;
use lanterna_kit::theme::{self, Color};
use lanterna_kit::util::Rect;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB,
};

/// Width of the message text.
pub(crate) const TEXT_W: f32 = 372.0;

pub(crate) const PAD_X: f32 = 24.0;

const PAD_TOP: f32 = 24.0;

pub(crate) const PAD_BOTTOM: f32 = 20.0;

/// Space between the message and the buttons.
pub(crate) const TEXT_GAP: f32 = 24.0;

const BUTTON_H: f32 = theme::SETTINGS_CONTROL_H;

pub(crate) const BUTTON_GAP: f32 = 8.0;

pub(crate) const BUTTON_MIN_W: f32 = 96.0;

const BUTTON_PAD_X: f32 = 22.0;

pub(crate) const TEXT_SIZE: f32 = theme::FONT_BODY + 1.0;

pub(crate) const CHECK_SIZE: f32 = 18.0;

pub(crate) const CHECK_PAD: f32 = 4.0;

pub(crate) const CHECK_GAP: f32 = 9.0;

/// Background of the installer window, so that the two dialogs of the family match.
pub(crate) const BACKGROUND: Color = Color::rgba(0.032, 0.036, 0.049, 1.0);

/// Index of the primary button (OK or Yes); the secondary one (Cancel or No) is 1.
pub(crate) const PRIMARY: usize = 0;

/// Index following the buttons in the cyclic focus order.
pub(crate) const CHECK: usize = 2;

/// Where everything goes, in dip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Layout {
    /// Client size.
    pub(crate) size: (f32, f32),
    pub(crate) text: Rect,
    pub(crate) check: Option<Rect>,
    pub(crate) buttons: [Rect; 2],
}

/// Lays out the message, optional check box and two buttons at the bottom right.
pub(crate) fn layout(text_h: f32, label_w: [f32; 2], check_w: Option<f32>) -> Layout {
    let widths = label_w.map(|w| (w + 2.0 * BUTTON_PAD_X).max(BUTTON_MIN_W));
    let text = Rect::new(PAD_X, PAD_TOP, TEXT_W, text_h.max(1.0));
    let check = check_w.map(|w| {
        Rect::new(
            PAD_X,
            text.bottom() + TEXT_GAP / 2.0,
            w + CHECK_SIZE + CHECK_GAP + 2.0 * CHECK_PAD,
            BUTTON_H,
        )
    });
    let w = TEXT_W
        .max(widths[0] + widths[1] + BUTTON_GAP)
        .max(check.map_or(0.0, |r| r.w))
        + 2.0 * PAD_X;
    let y = text.bottom() + TEXT_GAP + check.map_or(0.0, |r| r.h);
    let second = Rect::new(w - PAD_X - widths[1], y, widths[1], BUTTON_H);
    let first = Rect::new(second.x - BUTTON_GAP - widths[0], y, widths[0], BUTTON_H);
    Layout {
        size: (w, y + BUTTON_H + PAD_BOTTOM),
        text,
        check,
        buttons: [first, second],
    }
}

/// What a key does in the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyAction {
    /// Moves the keyboard focus to a control.
    Focus(usize),
    /// Presses a button.
    Press(usize),
    /// Toggles the check box.
    Toggle,
    /// Closes the dialog without an answer.
    Dismiss,
}

/// Maps keys to actions starting from the focused control.
pub(crate) fn key_action(
    key: u16,
    focus: usize,
    has_check: bool,
    shift: bool,
) -> Option<KeyAction> {
    let stops = if has_check { 3 } else { 2 };
    match key {
        k if k == VK_LEFT.0 || (k == VK_TAB.0 && shift) => {
            Some(KeyAction::Focus((focus + stops - 1) % stops))
        }
        k if k == VK_RIGHT.0 || k == VK_TAB.0 => Some(KeyAction::Focus((focus + 1) % stops)),
        k if k == VK_SPACE.0 && focus == CHECK => Some(KeyAction::Toggle),
        k if k == VK_RETURN.0 && focus == CHECK => Some(KeyAction::Press(PRIMARY)),
        k if k == VK_RETURN.0 || k == VK_SPACE.0 => Some(KeyAction::Press(focus)),
        k if k == VK_ESCAPE.0 => Some(KeyAction::Dismiss),
        _ => None,
    }
}

/// The answer of a closed dialog: true only when the primary button was pressed.
pub(crate) fn is_affirmative(chosen: Option<usize>) -> bool {
    chosen == Some(PRIMARY)
}

/// The labels of the buttons, primary first.
pub(crate) fn label_keys(buttons: Buttons) -> [Key; 2] {
    match buttons {
        Buttons::OkCancel => [Key::DialogOk, Key::SetupCancel],
        Buttons::YesNo => [Key::SettingYes, Key::SettingNo],
        Buttons::Download => [Key::SpeechDownloadButton, Key::SetupCancel],
        Buttons::Translate => [Key::TranslateAskYes, Key::TranslateAskNo],
        Buttons::DeleteKeep => [Key::TranslationDeleteModel, Key::TranslationKeepModel],
        Buttons::OpenAddress => [Key::AddressOpen, Key::SetupCancel],
        Buttons::FullResolution => [Key::Insta360PlayFull, Key::Insta360KeepPreview],
        Buttons::SleepCountdown => [Key::SetupCancel, Key::SleepNow],
    }
}

/// Top left of a window of `size` centred on `anchor` and kept inside `work` (both as left, top,
/// right, bottom in pixels).
pub(crate) fn place(anchor: [i32; 4], size: (i32, i32), work: [i32; 4]) -> (i32, i32) {
    let centred = |lo: i32, hi: i32, len: i32| lo + (hi - lo - len) / 2;
    let x = centred(anchor[0], anchor[2], size.0)
        .min(work[2] - size.0)
        .max(work[0]);
    let y = centred(anchor[1], anchor[3], size.1)
        .min(work[3] - size.1)
        .max(work[1]);
    (x, y)
}

/// Device pixels of a length in dip, rounded up so that the drawing always covers the client area.
pub(crate) fn pixels(dip: f32, scale: f32) -> i32 {
    (dip * scale).ceil() as i32
}
