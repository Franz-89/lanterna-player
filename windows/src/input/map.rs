//! Mapping keys and characters to commands, key names and stepped values.

use super::table::BINDINGS;
use super::types::Binding;
use super::types::Command;
use super::types::KeyCode;
use super::types::KeyScope;
use super::types::Modifier;
use super::types::Mods;
use crate::strings::{self, Key as Text};
use Modifier::{Alt, Ctrl, None as Plain, Shift};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_ADD, VK_APPS, VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_NEXT, VK_OEM_COMMA,
    VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SNAPSHOT, VK_SPACE,
    VK_SUBTRACT, VK_TAB, VK_UP,
};

/// Maps a key press to a command for `scope`. `focus_active` is true while a control has the keyboard focus.
pub fn map_key(vk: VIRTUAL_KEY, m: Mods, focus_active: bool, scope: KeyScope) -> Option<Command> {
    // Alt and Ctrl bindings ignore Shift; with Shift alone the Shift rows come before the plain ones.
    let passes: &[Modifier] = if m.alt {
        &[Alt]
    } else if m.ctrl {
        &[Ctrl]
    } else if m.shift {
        &[Shift, Plain]
    } else {
        &[Plain]
    };
    passes.iter().find_map(|pass| {
        BINDINGS
            .iter()
            .find(|b| {
                b.modifier == *pass
                    && b.key == KeyCode::Vk(vk)
                    && b.when.holds(focus_active)
                    && b.scope.matches(scope)
            })
            .map(|b| b.command)
    })
}

/// Layout-independent characters: `[` and `]` need different keys on different keyboards.
pub fn map_char(c: char, scope: KeyScope) -> Option<Command> {
    BINDINGS
        .iter()
        .find(|b| b.key == KeyCode::Char(c) && b.scope.matches(scope))
        .map(|b| b.command)
}

/// The key caps of a binding, modifier first: `["Ctrl", "O"]`. With `spoken` the arrows are words, for
/// assistive technology; otherwise they are symbols.
pub fn caps(b: &Binding, spoken: bool) -> Vec<String> {
    let mut caps = Vec::with_capacity(2);
    match b.modifier {
        Modifier::None => {}
        Modifier::Shift => caps.push(strings::text(Text::KeyShift).to_string()),
        Modifier::Ctrl => caps.push(strings::text(Text::KeyCtrl).to_string()),
        Modifier::Alt => caps.push(strings::text(Text::KeyAlt).to_string()),
    }
    caps.push(match b.key {
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Vk(vk) => vk_name(vk, spoken),
    });
    caps
}

/// Adds menu shortcuts from the same bindings shown by F1, picking the binding for `scope` first.
pub fn menu_keys(label: &str, commands: &[Command], scope: KeyScope) -> String {
    let keys: Vec<_> = commands
        .iter()
        .filter_map(|cmd| {
            BINDINGS
                .iter()
                .find(|b| b.command == *cmd && b.scope == scope)
                .or_else(|| {
                    BINDINGS
                        .iter()
                        .find(|b| b.command == *cmd && b.scope.matches(scope))
                })
        })
        .map(|b| caps(b, false).join("+"))
        .collect();
    strings::menu_shortcut(label, &keys.join(" / "))
}

/// Key hint for bar button tooltips, derived from [`BINDINGS`] for `scope`. Prefers a binding
/// specific to [`KeyScope::Image`] while in image scope, otherwise prefers a plain single-letter
/// key (formatted lowercase as on YouTube) among bindings active in `scope`.
pub fn tooltip_key(cmd: Command, scope: KeyScope) -> Option<String> {
    let is_plain_letter = |b: &&Binding| {
        b.modifier == Modifier::None
            && matches!(b.key, KeyCode::Vk(vk) if (u16::from(b'A')..=u16::from(b'Z')).contains(&vk.0))
    };
    let find_matching = |pred: &dyn Fn(&&Binding) -> bool| {
        BINDINGS
            .iter()
            .find(|b| b.command == cmd && pred(b) && is_plain_letter(b))
            .or_else(|| BINDINGS.iter().find(|b| b.command == cmd && pred(b)))
    };
    let binding = if scope == KeyScope::Image {
        find_matching(&|b| b.scope == KeyScope::Image)
            .or_else(|| find_matching(&|b| b.scope.matches(scope)))
    } else {
        find_matching(&|b| b.scope.matches(scope))
    }?;
    let joined = caps(binding, false).join("+");
    if binding.modifier == Modifier::None && joined.len() == 1 {
        Some(joined.to_ascii_lowercase())
    } else {
        Some(joined)
    }
}

fn vk_name(vk: VIRTUAL_KEY, spoken: bool) -> String {
    let arrow = |symbol: &str, word: Text| {
        if spoken {
            strings::text(word).to_string()
        } else {
            symbol.to_string()
        }
    };
    let text = |key: Text| strings::text(key).to_string();
    match vk {
        VK_LEFT => arrow("\u{2190}", Text::KeyLeft),
        VK_RIGHT => arrow("\u{2192}", Text::KeyRight),
        VK_UP => arrow("\u{2191}", Text::KeyUp),
        VK_DOWN => arrow("\u{2193}", Text::KeyDown),
        VK_SPACE => text(Text::KeySpace),
        VK_RETURN => text(Text::KeyEnter),
        VK_ESCAPE => text(Text::KeyEsc),
        VK_BACK => text(Text::KeyBackspace),
        VK_TAB => text(Text::KeyTab),
        VK_PRIOR => text(Text::KeyPageUp),
        VK_NEXT => text(Text::KeyPageDown),
        VK_SNAPSHOT => text(Text::KeyPrintScreen),
        VK_APPS => text(Text::KeyMenu),
        VK_OEM_COMMA => ",".to_string(),
        VK_OEM_PERIOD => ".".to_string(),
        VK_OEM_PLUS | VK_ADD => "+".to_string(),
        VK_OEM_MINUS | VK_SUBTRACT => "-".to_string(),
        v if (0x30..=0x39).contains(&v.0) => char::from(v.0 as u8).to_string(),
        v if (0x60..=0x69).contains(&v.0) => char::from((v.0 - 0x60 + 0x30) as u8).to_string(),
        v if (0x70..=0x87).contains(&v.0) => format!("F{}", v.0 - 0x6F),
        v => char::from_u32(u32::from(v.0)).map_or_else(String::new, |c| c.to_string()),
    }
}

/// Next speed for a step of `steps` quarter units, clamped to 0.25..=4.
pub fn stepped_speed(current: f64, steps: i32) -> f64 {
    let quarters = (current * 4.0).round() + f64::from(steps);
    (quarters / 4.0).clamp(0.25, 4.0)
}

/// Next volume for `steps` steps of `step` percent, clamped to 0..=130.
pub fn stepped_volume(current: f64, steps: i32, step: u32) -> f64 {
    (current + f64::from(steps) * f64::from(step)).clamp(0.0, lanterna_core::VOLUME_MAX)
}
